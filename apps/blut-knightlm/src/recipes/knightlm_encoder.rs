//! Recipe `knightlm_encoder`: the board-encoder arms (T4, T5) on the generic
//! trainer.
//!
//!   materialize_corpus -> train_model -> evaluate_checkpoint
//!
//! `model.encoder.task` run as a plan. A pretrained board encoder stays frozen;
//! a projector from it into the host's `<image>` slots trains with a LoRA
//! adapter, or alone in `projector-only` mode. The ingredients are
//! `knightlm_blut.task`'s, which train as the standalone loop does
//! (`model.blut_train.test_task_parity`). The export writes the `adapter/`,
//! `projector/` and `task.json` the server loads.
//!
//! The rows are a rules-QA or reasoning corpus converted by
//! `model.encoder.rows`. Rules questions cannot score these arms (the harness's
//! question path gives the model no soft tokens), so the evaluation plays the
//! holdout of `eval_corpus_dir`, Run 1 by default.
//!
//! Whether an encoder is good enough to train on is the training gate's
//! question (docs/model/training-gate.md, step 3), not checked here.

use std::path::{Path, PathBuf};

use blut::framework::error::RecipeError;
use blut::framework::plan::Plan;
use blut::recipes::recipe::Recipe;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::knightlm_lora::DEFAULT_CORPUS as RUN1;
use super::shared::{
    Evaluation, Nodes, Resolved, RunArgs, Training, bad, ingredient, positive, set_only,
    traversal_free,
};
use crate::runctx::sha256_file;
use crate::stages::evaluate_checkpoint::Layout;
use crate::stages::materialize_corpus::{Board, Compiler, Rows};

/// The rules-QA corpus the training gate trains T4 and T5 on.
pub const DEFAULT_CORPUS: &str =
    "/mnt/4tb/artifacts/KnightLM/expire/corpus/s0-rules-qa-pilot-2026-11b-t0";

/// `model.encoder.task`'s `MIN_FREE_VRAM_GB`, an estimate.
pub const DEFAULT_MIN_VRAM_MIB: u64 = 10 * 1024;

#[derive(Default)]
pub struct KnightlmEncoder;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[non_exhaustive]
pub struct Args {
    /// The pretrained board encoder (`encoder.pt`; `model.encoder.pretrain`
    /// writes it to `<out>/encoder`).
    pub encoder_dir: PathBuf,
    /// Start from this projector (`model.encoder.align`) instead of a fresh one.
    #[serde(default)]
    pub projector_dir: Option<PathBuf>,
    /// `play-enc` (T4: board tokens and rule facts) or `play-enc-cgt` (T5: the
    /// graph text as well).
    #[serde(default = "default_kind")]
    pub kind: String,
    /// `joint`: the projector and a LoRA adapter train together.
    /// `projector-only`: the projector alone, on the frozen base.
    #[serde(default = "default_mode")]
    pub mode: String,
    /// The `knightlm` binary that writes the graph text; `play-enc-cgt` needs it.
    #[serde(default)]
    pub knightlm_bin: Option<PathBuf>,
    /// Corpus directory: rules QA or a reasoning corpus.
    #[serde(default = "default_corpus")]
    pub corpus_dir: PathBuf,
    /// Train on the first N rows of the corpus.
    #[serde(default = "default_rows")]
    pub rows: u64,
    /// The corpus of played moves whose holdout the evaluation scores.
    #[serde(default = "default_eval_corpus")]
    pub eval_corpus_dir: PathBuf,
    /// The projector's learning rate, as a multiple of `lr`.
    #[serde(default = "default_projector_lr_mult")]
    pub projector_lr_mult: f64,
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

fn default_kind() -> String {
    "play-enc".into()
}
fn default_mode() -> String {
    "joint".into()
}
fn default_corpus() -> PathBuf {
    DEFAULT_CORPUS.into()
}
fn default_rows() -> u64 {
    20_000
}
fn default_eval_corpus() -> PathBuf {
    RUN1.into()
}
fn default_projector_lr_mult() -> f64 {
    5.0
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

/// The sha256 of the weights in a directory the run starts from.
fn weights(field: &'static str, dir: &Path, file: &str) -> Result<String, RecipeError> {
    traversal_free(field, dir)?;
    let path = dir.join(file);
    sha256_file(&path).map_err(|e| bad(field, format!("cannot read {}: {e}", path.display())))
}

/// The plan's three nodes. Like [`Recipe::compile`], it copies the training
/// code into the run directory.
pub fn nodes(args: &Args) -> Result<Nodes, RecipeError> {
    let layout = match args.mode.as_str() {
        "joint" => Layout::ExportedBoard,
        "projector-only" => Layout::ExportedProjector,
        other => {
            return Err(bad(
                "mode",
                format!("'{other}' must be joint or projector-only"),
            ));
        }
    };
    let (prefix, compiler) = match (args.kind.as_str(), &args.knightlm_bin) {
        ("play-enc", None) => ("t4", None),
        ("play-enc-cgt", Some(path)) => {
            traversal_free("knightlm_bin", path)?;
            let sha256 = sha256_file(path).map_err(|e| {
                bad(
                    "knightlm_bin",
                    format!("cannot read {}: {e}", path.display()),
                )
            })?;
            let path = path.clone();
            ("t5", Some(Compiler { path, sha256 }))
        }
        ("play-enc", Some(_)) => {
            return Err(bad("knightlm_bin", "only play-enc-cgt rows use it"));
        }
        ("play-enc-cgt", None) => {
            return Err(bad(
                "knightlm_bin",
                "play-enc-cgt rows need the knightlm binary, which writes their graph text",
            ));
        }
        (other, _) => {
            return Err(bad(
                "kind",
                format!("'{other}' must be play-enc or play-enc-cgt"),
            ));
        }
    };
    if args.rows == 0 {
        return Err(bad("rows", "must be > 0"));
    }
    positive("projector_lr_mult", args.projector_lr_mult)?;
    traversal_free("eval_corpus_dir", &args.eval_corpus_dir)?;
    let encoder_sha256 = weights("encoder_dir", &args.encoder_dir, "encoder.pt")?;
    let projector_sha256 = args
        .projector_dir
        .as_deref()
        .map(|dir| weights("projector_dir", dir, "projector.pt"))
        .transpose()?;
    let run = Resolved::new(&args.run, &args.corpus_dir, prefix)?;
    let format = &run.corpus.format;
    if !["knightlm-s0-rules-qa-", "knightlm-lichess-v2-reasoning-"]
        .iter()
        .any(|known| format.starts_with(known))
    {
        return Err(bad(
            "corpus_dir",
            format!("a {format} corpus has no completions to train on: use rules QA or reasoning"),
        ));
    }
    let a = &args.run;
    let python = |kind: &str, target: &str, kwargs| {
        ingredient(
            kind,
            "python",
            json!({"target": format!("knightlm_blut.task:{target}"), "kwargs": set_only(kwargs)}),
        )
    };
    let config = json!({
        "mode": args.mode, "epochs": a.epochs, "batch_size": args.batch_size,
        "grad_accum": args.grad_accum, "seq_len": a.seq_len, "lr": a.lr,
        "projector_lr_mult": args.projector_lr_mult, "rank": a.rank, "alpha": a.alpha,
        "seed": a.seed, "warmup_ratio": a.warmup_ratio, "lr_scheduler": a.lr_scheduler,
        "max_grad_norm": a.max_grad_norm, "max_steps": a.max_steps, "rows": args.rows,
    });
    let training = Training {
        model: python(
            "model",
            "build_model",
            json!({
                "base_dir": run.base_dir, "base_sha256": run.checked_base_sha256(),
                "form": args.mode, "seq_len": a.seq_len, "dtype": "bfloat16",
                "encoder_dir": args.encoder_dir, "encoder_sha256": encoder_sha256,
                "projector_dir": args.projector_dir, "projector_sha256": projector_sha256,
                "lora_rank": a.rank, "lora_alpha": a.alpha,
                "lora_target_regex": run.lora_target_regex(),
            }),
        ),
        loss: python("loss", "build_loss", json!({})),
        step: python(
            "step",
            "build_step",
            json!({"max_grad_norm": a.max_grad_norm}),
        ),
        param_groups: vec![json!({"match": "projector.", "lr_mult": args.projector_lr_mult})],
        collate: "knightlm_blut.task:collate",
        export: python(
            "checkpoint",
            "build_export",
            json!({
                "kind": args.kind,
                "encoder_dir": args.encoder_dir,
                "base_sha256": run.profile.weights_sha256,
                "corpus_manifest_sha256": run.corpus.manifest_sha256,
                "compiler_sha256": compiler.as_ref().map(|c| &c.sha256),
                // What the manifests record. Only what decides the weights:
                // this is in the trainer's cache key.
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
        flags: vec!["--prompt-kind".into(), args.kind.clone()],
        corpus_dir: Some(args.eval_corpus_dir.clone()),
        encoder_dir: Some(args.encoder_dir.clone()),
    };
    let board = Board {
        kind: args.kind.clone(),
        limit: Some(args.rows),
        compiler,
    };
    run.nodes(Rows::Board, Some(board), training, evaluation)
}

impl Recipe for KnightlmEncoder {
    type Backend = blut_backends::HfTrainerBackend;
    const NAME: &'static str = "knightlm_encoder";
    const DESCRIPTION: &'static str = "KnightLM board-encoder arms (T4, T5): train a projector from a frozen, pretrained board \
         encoder into the host, with a LoRA adapter or alone, on the generic trainer; export what \
         the server loads, and score it on played moves with the external harness.";
    type Args = Args;
    const CATEGORY: blut::recipes::recipe::RecipeCategory =
        blut::recipes::recipe::RecipeCategory::Train;
    const OUTPUT_KIND: &'static str = "checkpoint.hf";

    fn compile(&self, args: Self::Args) -> Result<Plan<(), Self::Backend>, RecipeError> {
        nodes(&args)?.plan(Self::NAME, &args)
    }
}

blut::register_recipe!(KnightlmEncoder);
