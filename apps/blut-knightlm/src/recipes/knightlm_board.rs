//! Recipe `knightlm_board`: an image-text LoRA on the corpus's own prompts, on
//! the generic trainer.
//!
//!   materialize_corpus -> train_model -> evaluate_checkpoint
//!
//! The same training as `knightlm_lora`, through stock `train_model`
//! ingredients: the `hf_image_text_lora` model, the `image_text_chat` collate
//! (`knightlm_blut.board:collate`, which reads its settings from a file this
//! recipe writes into the code copy), a token-weighted step over `grad_accum`
//! micro-batches, `adamw` and the `per_step` schedule. Rows keep their loss
//! spans, so a corpus with tool results (reasoning v2, variant b) trains on the
//! calls and not on the results. The checkpoints hold the adapter only, and the
//! `save_adapter` export writes the adapter that is evaluated.

use std::path::PathBuf;

use blut::framework::error::RecipeError;
use blut::framework::plan::Plan;
use blut::recipes::recipe::Recipe;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::knightlm_lora::DEFAULT_CORPUS;
use super::shared::{Evaluation, Nodes, Resolved, RunArgs, Training, bad, ingredient, set_only};
use crate::stages::evaluate_checkpoint::Layout;
use crate::stages::materialize_corpus::Rows;

/// The training gate's figure for this LoRA (docs/model/training-gate.md).
pub const DEFAULT_MIN_VRAM_MIB: u64 = 21 * 1024;

/// The collate's settings in the code copy, beside `knightlm_blut/board.py`.
const COLLATE_CONFIG: &str = "knightlm_blut/board.json";

#[derive(Default)]
pub struct KnightlmBoard;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[non_exhaustive]
pub struct Args {
    /// Corpus directory (Run 1 by default).
    #[serde(default = "default_corpus")]
    pub corpus_dir: PathBuf,
    /// What happens to a row longer than `seq_len`: `drop_row` leaves it out of
    /// its batch, `drop_batch` drops the batch, `error` stops the run.
    #[serde(default = "default_long_rows")]
    pub long_rows: String,
    #[serde(default = "default_batch")]
    pub batch_size: u32,
    /// Micro-batches per optimizer step.
    #[serde(default = "default_accum")]
    pub grad_accum: u32,
    /// Free VRAM, in MiB, a GPU must have before the engine starts training.
    #[serde(default = "default_min_vram_mib")]
    pub min_vram_mib: u64,
    #[serde(flatten)]
    pub run: RunArgs,
}

fn default_corpus() -> PathBuf {
    DEFAULT_CORPUS.into()
}
fn default_long_rows() -> String {
    "drop_row".into()
}
fn default_batch() -> u32 {
    4
}
fn default_accum() -> u32 {
    8
}
fn default_min_vram_mib() -> u64 {
    DEFAULT_MIN_VRAM_MIB
}

/// The harness's prompt kind for a corpus, and whether the serving predictor
/// speaks it. The kind is the manifest's when it names one; the plain corpus
/// trains the move-only prompt and the first reasoning corpus the play prompt.
fn prompt_kind(format: &str, named: Option<&str>) -> (String, bool) {
    let kind = named.unwrap_or(match format {
        "knightlm-lichess-v2-reasoning-v1" => "play",
        _ => "move",
    });
    // Answering a play-reads prompt takes a tool loop the predictor does not have.
    (kind.to_owned(), kind != "play-reads")
}

/// The plan's three nodes. Like [`Recipe::compile`], it copies the training
/// code into the run directory.
pub fn nodes(args: &Args) -> Result<Nodes, RecipeError> {
    if !matches!(args.long_rows.as_str(), "drop_row" | "drop_batch" | "error") {
        return Err(bad(
            "long_rows",
            format!("'{}' must be drop_row, drop_batch or error", args.long_rows),
        ));
    }
    let run = Resolved::new(&args.run, &args.corpus_dir, "board")?;
    let a = &args.run;
    let collate = json!({
        "processor": run.base_dir, "seq_len": a.seq_len, "long_rows": args.long_rows,
    });
    let training = Training {
        model: ingredient(
            "model",
            "hf_image_text_lora",
            set_only(json!({
                "base_model": run.base_dir, "base_sha256": run.checked_base_sha256(),
                "dtype": "bfloat16", "lora_rank": a.rank, "lora_alpha": a.alpha,
                "lora_target_regex": run.lora_target_regex(),
            })),
        ),
        loss: ingredient("loss", "causal_lm", json!({})),
        step: ingredient(
            "step",
            "token_weighted",
            json!({"max_grad_norm": a.max_grad_norm}),
        ),
        param_groups: Vec::new(),
        collate: "knightlm_blut.board:collate",
        export: ingredient("checkpoint", "save_adapter", json!({})),
        batch_size: args.batch_size,
        grad_accum: args.grad_accum,
        shuffle: true,
        min_vram_mib: args.min_vram_mib,
        files: vec![(COLLATE_CONFIG, format!("{collate:#}\n"))],
    };
    let (kind, servable) = prompt_kind(&run.corpus.format, run.corpus.prompt_kind.as_deref());
    let evaluation = Evaluation {
        layout: Layout::ExportedAdapter,
        servable,
        flags: vec!["--prompt-kind".into(), kind],
        corpus_dir: None,
        encoder_dir: None,
    };
    run.nodes(Rows::Segments, None, training, evaluation)
}

impl Recipe for KnightlmBoard {
    type Backend = blut_backends::HfTrainerBackend;
    const NAME: &'static str = "knightlm_board";
    const DESCRIPTION: &'static str = "KnightLM image-text LoRA on the generic trainer: materialize a corpus with its prompts and \
         loss spans, train an adapter with token-weighted accumulation and trainable-only \
         checkpoints, export it, and evaluate it with the external harness.";
    type Args = Args;
    const CATEGORY: blut::recipes::recipe::RecipeCategory =
        blut::recipes::recipe::RecipeCategory::Train;
    const OUTPUT_KIND: &'static str = "checkpoint.hf";

    fn compile(&self, args: Self::Args) -> Result<Plan<(), Self::Backend>, RecipeError> {
        nodes(&args)?.plan(Self::NAME, &args)
    }
}

blut::register_recipe!(KnightlmBoard);
