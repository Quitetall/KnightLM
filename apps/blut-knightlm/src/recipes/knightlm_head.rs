//! Recipe `knightlm_head`: the human-only move head (arm S1) on the generic
//! trainer.
//!
//!   materialize_corpus -> train_model -> evaluate_checkpoint
//!
//! `model.policy_head.train` run as a plan. The ingredients are
//! `knightlm_blut.joint`'s, which train as the standalone loop does
//! (`model.blut_train.test_parity`): the host and a fresh move head, their
//! joint loss, the windowed step and the serve-tokenised collate, with a stock
//! `adamw` (the head at `head_lr_mult` times the learning rate) and the
//! `per_step` schedule. The checkpoints hold the trained weights only. The
//! export writes the `adapter/` and `head/` directories the server loads, and
//! the evaluation scores them with the `play-head` prompt and the harness's
//! move-head axis.
//!
//! In `head-only` mode the base is frozen and no adapter is trained.

use std::path::PathBuf;

use blut::framework::error::RecipeError;
use blut::framework::plan::Plan;
use blut::recipes::recipe::Recipe;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::shared::{
    Evaluation, Nodes, Resolved, RunArgs, Training, bad, ingredient, positive, set_only,
};
use crate::stages::evaluate_checkpoint::Layout;
use crate::stages::materialize_corpus::Rows;

/// Run 1 with a reasoning on every row, which the joint loss needs.
pub const DEFAULT_CORPUS: &str =
    "/mnt/4tb/artifacts/KnightLM/expire/corpus/run1-reasoning-2026-09-a";

/// `model.policy_head.train`'s `MIN_FREE_VRAM_GB`, an estimate.
pub const DEFAULT_MIN_VRAM_MIB: u64 = 12 * 1024;

#[derive(Default)]
pub struct KnightlmHead;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[non_exhaustive]
pub struct Args {
    /// Corpus directory. `joint` mode needs a reasoning corpus.
    #[serde(default = "default_corpus")]
    pub corpus_dir: PathBuf,
    /// `joint`: the head and a LoRA adapter train together, on the head's loss
    /// and the language loss. `head-only`: the head alone, on the frozen base.
    #[serde(default = "default_mode")]
    pub mode: String,
    /// The head's learning rate, as a multiple of `lr`.
    #[serde(default = "default_head_lr_mult")]
    pub head_lr_mult: f64,
    /// Weight of the head's loss beside the language loss.
    #[serde(default = "default_head_weight")]
    pub head_weight: f64,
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
fn default_mode() -> String {
    "joint".into()
}
fn default_head_lr_mult() -> f64 {
    10.0
}
fn default_head_weight() -> f64 {
    1.0
}
fn default_batch() -> u32 {
    8
}
fn default_accum() -> u32 {
    4
}
fn default_min_vram_mib() -> u64 {
    DEFAULT_MIN_VRAM_MIB
}

/// The plan's three nodes. Like [`Recipe::compile`], it copies the training
/// code into the run directory.
pub fn nodes(args: &Args) -> Result<Nodes, RecipeError> {
    let layout = match args.mode.as_str() {
        "joint" => Layout::ExportedHead,
        "head-only" => Layout::ExportedHeadOnly,
        other => {
            return Err(bad("mode", format!("'{other}' must be joint or head-only")));
        }
    };
    positive("head_lr_mult", args.head_lr_mult)?;
    positive("head_weight", args.head_weight)?;
    let run = Resolved::new(&args.run, &args.corpus_dir, "head")?;
    let reasoning = run
        .corpus
        .format
        .starts_with("knightlm-lichess-v2-reasoning-");
    if !reasoning && (args.mode == "joint" || run.corpus.format != "knightlm-lichess-v2") {
        return Err(bad(
            "corpus_dir",
            format!(
                "a {} corpus cannot train the move head in {} mode: joint needs a reasoning \
                 corpus, head-only a corpus of played moves",
                run.corpus.format, args.mode
            ),
        ));
    }
    let a = &args.run;
    let python = |kind: &str, target: &str, kwargs| {
        ingredient(
            kind,
            "python",
            json!({"target": format!("knightlm_blut.joint:{target}"), "kwargs": set_only(kwargs)}),
        )
    };
    let config = json!({
        "mode": args.mode, "epochs": a.epochs, "batch_size": args.batch_size,
        "grad_accum": args.grad_accum, "seq_len": a.seq_len, "lr": a.lr,
        "head_lr_mult": args.head_lr_mult, "head_weight": args.head_weight, "rank": a.rank,
        "alpha": a.alpha, "seed": a.seed, "warmup_ratio": a.warmup_ratio,
        "lr_scheduler": a.lr_scheduler, "max_grad_norm": a.max_grad_norm, "max_steps": a.max_steps,
    });
    let training = Training {
        model: python(
            "model",
            "build_model",
            json!({
                "base_dir": run.base_dir, "base_sha256": run.checked_base_sha256(),
                "mode": args.mode, "seq_len": a.seq_len, "dtype": "bfloat16",
                "lora_rank": a.rank, "lora_alpha": a.alpha,
                "lora_target_regex": run.lora_target_regex(),
            }),
        ),
        loss: python(
            "loss",
            "build_loss",
            json!({"head_weight": args.head_weight}),
        ),
        step: python(
            "step",
            "build_step",
            json!({"max_grad_norm": a.max_grad_norm}),
        ),
        param_groups: vec![json!({"match": "head.", "lr_mult": args.head_lr_mult})],
        collate: "knightlm_blut.joint:collate",
        export: python(
            "checkpoint",
            "build_export",
            json!({
                "base_sha256": run.profile.weights_sha256,
                "corpus_manifest_sha256": run.corpus.manifest_sha256,
                // What the head's manifest records. Only what decides the
                // weights: this is in the trainer's cache key.
                "train": {"config": config, "device": "cuda", "dtype": "bfloat16"},
            }),
        ),
        batch_size: args.batch_size,
        grad_accum: args.grad_accum,
        shuffle: true,
        min_vram_mib: args.min_vram_mib,
        files: Vec::new(),
    };
    let evaluation = Evaluation {
        layout,
        servable: true,
        flags: ["--prompt-kind", "play-head", "--move-head"]
            .map(String::from)
            .to_vec(),
        corpus_dir: None,
        encoder_dir: None,
    };
    run.nodes(Rows::Head, None, training, evaluation)
}

impl Recipe for KnightlmHead {
    type Backend = blut_backends::HfTrainerBackend;
    const NAME: &'static str = "knightlm_head";
    const DESCRIPTION: &'static str = "KnightLM move head: train the human-only move head jointly with an image-text LoRA (or \
         alone on the frozen base) on a reasoning corpus with the generic trainer, export the \
         adapter and head the server loads, and score them with the external harness.";
    type Args = Args;
    const CATEGORY: blut::recipes::recipe::RecipeCategory =
        blut::recipes::recipe::RecipeCategory::Train;
    const OUTPUT_KIND: &'static str = "checkpoint.hf";

    fn compile(&self, args: Self::Args) -> Result<Plan<(), Self::Backend>, RecipeError> {
        nodes(&args)?.plan(Self::NAME, &args)
    }
}

blut::register_recipe!(KnightlmHead);
