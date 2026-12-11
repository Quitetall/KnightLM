//! What `knightlm_head`, `knightlm_board` and `knightlm_encoder` share: the
//! run's common arguments, the checks on them, and the three nodes they wire:
//!
//!   materialize_corpus -> train_model -> evaluate_checkpoint
//!
//! The trainer is blut-cookbooks' generic `train_model`. The engine gives it a
//! checkpoint slot, so a killed run resumes from its last step checkpoint when
//! the same command is run again; `hf_sft_train`'s run-state gate
//! (`claim_run`) is not needed.

use std::path::{Path, PathBuf};

use blut::framework::error::RecipeError;
use blut::framework::plan::Plan;
use blut_backends::HfTrainerBackend;
use blut_cookbook_core::stages::TrainModel;
use blut_cookbook_core::stages::train_model;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::profile::{self, BaseProfile};
use crate::runctx::sha256_file;
use crate::stages::evaluate_checkpoint::Layout;
use crate::stages::materialize_corpus::Rows;
use crate::stages::{
    EvaluateCheckpoint, MaterializeCorpus, evaluate_checkpoint, materialize_corpus,
};

/// `torch.optim.AdamW`'s default, which KnightLM's own loops and the image-text
/// trainer use; the trainer's `adamw` ingredient defaults to 0.
pub const WEIGHT_DECAY: f64 = 0.01;

pub(crate) fn bad(field: &'static str, message: impl Into<String>) -> RecipeError {
    RecipeError::InvalidArgs {
        field: Some(field),
        message: message.into(),
    }
}

pub(crate) fn traversal_free(field: &'static str, p: &Path) -> Result<(), RecipeError> {
    if p.as_os_str().is_empty() {
        return Err(bad(field, "must be non-empty"));
    }
    if p.components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(bad(field, format!("'{}' contains '..'", p.display())));
    }
    Ok(())
}

pub(crate) fn safe_ident(field: &'static str, s: &str) -> Result<(), RecipeError> {
    if s.is_empty()
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
        || s.starts_with(['.', '-'])
        || s.contains("..")
    {
        return Err(bad(
            field,
            format!("'{s}' must be [A-Za-z0-9_.-], not starting with . or -"),
        ));
    }
    Ok(())
}

pub(crate) fn positive(field: &'static str, x: f64) -> Result<(), RecipeError> {
    if x > 0.0 && x.is_finite() {
        Ok(())
    } else {
        Err(bad(field, format!("must be positive and finite, got {x}")))
    }
}

/// The arguments these recipes take, flattened into each one's own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[non_exhaustive]
pub struct RunArgs {
    /// Run name; its directory under `run_root` holds the ledger and the copy
    /// of the training code. Default: `<recipe>-<base>-<corpus manifest sha[..12]>`.
    #[serde(default)]
    pub run: Option<String>,
    #[serde(default = "default_run_root")]
    pub run_root: PathBuf,
    /// Base-model profile: `smolvlm-500m` (default) or `qwen3_5-0.8b`.
    #[serde(default = "default_base")]
    pub base: String,
    /// Override the profile's snapshot directory.
    #[serde(default)]
    pub base_dir: Option<PathBuf>,
    /// Override the LoRA target regex (full match on module names).
    #[serde(default)]
    pub lora_target_regex: Option<String>,
    #[serde(default = "default_rank")]
    pub rank: u32,
    #[serde(default = "default_alpha")]
    pub alpha: u32,
    #[serde(default = "default_lr")]
    pub lr: f64,
    #[serde(default = "default_epochs")]
    pub epochs: u32,
    #[serde(default = "default_seq_len")]
    pub seq_len: u32,
    #[serde(default = "default_seed")]
    pub seed: u64,
    /// `transformers.get_scheduler`'s curve, advanced once per optimizer step:
    /// `cosine`, `linear` or `constant`.
    #[serde(default = "default_scheduler")]
    pub lr_scheduler: String,
    #[serde(default = "default_warmup")]
    pub warmup_ratio: f64,
    #[serde(default = "default_clip")]
    pub max_grad_norm: f64,
    /// Optimizer steps between the checkpoints a killed run resumes from.
    #[serde(default = "default_save_steps")]
    pub save_steps: u32,
    /// Stop after this many optimizer steps (smokes). Default: the full epochs.
    #[serde(default)]
    pub max_steps: Option<u64>,
    #[serde(default = "default_logging_steps")]
    pub logging_steps: u32,
    /// Holdout rows the evaluation scores (first N, manifest order).
    #[serde(default = "default_eval_rows")]
    pub eval_rows: u64,
    /// Set false to skip evaluation.
    #[serde(default = "default_true")]
    pub evaluate: bool,
    /// Baseline scorecard directory for `model.eval.compare` (per-axis, no composite).
    #[serde(default)]
    pub baseline: Option<PathBuf>,
    /// Checkout providing `model.eval` (default: this KnightLM checkout).
    #[serde(default)]
    pub eval_repo: Option<PathBuf>,
    #[serde(default)]
    pub eval_out_root: Option<PathBuf>,
    /// Extra `model.eval.run` flags (e.g. `--no-stockfish`).
    #[serde(default)]
    pub eval_args: Vec<String>,
}

fn default_run_root() -> PathBuf {
    super::knightlm_lora::DEFAULT_RUN_ROOT.into()
}
fn default_base() -> String {
    "smolvlm-500m".into()
}
fn default_rank() -> u32 {
    8
}
fn default_alpha() -> u32 {
    16
}
fn default_lr() -> f64 {
    2e-4
}
fn default_epochs() -> u32 {
    1
}
fn default_seq_len() -> u32 {
    2048
}
fn default_seed() -> u64 {
    42
}
fn default_scheduler() -> String {
    "cosine".into()
}
fn default_warmup() -> f64 {
    0.03
}
fn default_clip() -> f64 {
    1.0
}
fn default_save_steps() -> u32 {
    500
}
fn default_logging_steps() -> u32 {
    10
}
fn default_eval_rows() -> u64 {
    1000
}
fn default_true() -> bool {
    true
}

/// The corpus, from its manifest.
pub(crate) struct Corpus {
    pub dir: PathBuf,
    pub manifest_sha256: String,
    pub format: String,
    /// The play prompt its rows were written with, when the manifest names one.
    pub prompt_kind: Option<String>,
}

impl Corpus {
    fn read(dir: &Path) -> Result<Self, RecipeError> {
        traversal_free("corpus_dir", dir)?;
        let path = dir.join("manifest.json");
        let refuse = |e: String| bad("corpus_dir", format!("cannot read {}: {e}", path.display()));
        let manifest_sha256 = sha256_file(&path).map_err(|e| refuse(e.to_string()))?;
        let text = std::fs::read_to_string(&path).map_err(|e| refuse(e.to_string()))?;
        let manifest: Value = serde_json::from_str(&text).map_err(|e| refuse(e.to_string()))?;
        let field = |key: &str| manifest[key].as_str().map(str::to_owned);
        Ok(Self {
            dir: dir.to_path_buf(),
            manifest_sha256,
            format: field("format").ok_or_else(|| refuse("it names no format".into()))?,
            prompt_kind: field("prompt_kind"),
        })
    }
}

/// A checked run: the arguments resolved against the base profile and the
/// corpus manifest.
pub(crate) struct Resolved<'a> {
    pub args: &'a RunArgs,
    pub profile: &'static BaseProfile,
    pub base_dir: PathBuf,
    pub corpus: Corpus,
    pub run: String,
    pub run_dir: PathBuf,
}

/// What is each recipe's own in the `train_model` node.
pub(crate) struct Training {
    pub model: Value,
    pub loss: Value,
    pub step: Value,
    /// `param_groups` of the optimizer.
    pub param_groups: Vec<Value>,
    pub collate: &'static str,
    pub export: Value,
    pub batch_size: u32,
    pub grad_accum: u32,
    pub shuffle: bool,
    pub min_vram_mib: u64,
    /// Text files the recipe adds to the code copy.
    pub files: Vec<(&'static str, String)>,
}

/// What is each recipe's own in the `evaluate_checkpoint` node.
pub(crate) struct Evaluation {
    pub layout: Layout,
    /// Whether the serving predictor can speak the prompt the rows train.
    pub servable: bool,
    /// Flags before the run's own `eval_args`, which can override them.
    pub flags: Vec<String>,
    /// The corpus whose holdout is scored, when it is not the training corpus.
    pub corpus_dir: Option<PathBuf>,
    /// The board encoder of the board layouts.
    pub encoder_dir: Option<PathBuf>,
}

/// An ingredient of the trainer, as its arguments spell one.
pub(crate) fn ingredient(kind: &str, name: &str, config: Value) -> Value {
    json!({"kind": kind, "name": name, "config": config})
}

/// `config` without its null entries: an option left unset is the ingredient's
/// own default.
pub(crate) fn set_only(config: Value) -> Value {
    match config {
        Value::Object(map) => map
            .into_iter()
            .filter(|(_, v)| !v.is_null())
            .collect::<Map<_, _>>()
            .into(),
        other => other,
    }
}

impl<'a> Resolved<'a> {
    pub fn new(args: &'a RunArgs, corpus_dir: &Path, prefix: &str) -> Result<Self, RecipeError> {
        let profile = profile::find(&args.base).ok_or_else(|| {
            bad(
                "base",
                format!(
                    "unknown base '{}'; known: {}",
                    args.base,
                    profile::keys().join(", ")
                ),
            )
        })?;
        if profile.extension.is_some() {
            return Err(bad(
                "base",
                format!(
                    "'{}' has an extended vocabulary, whose new rows only knightlm_lora trains",
                    args.base
                ),
            ));
        }
        traversal_free("run_root", &args.run_root)?;
        for (field, n) in [
            ("epochs", args.epochs),
            ("seq_len", args.seq_len),
            ("rank", args.rank),
            ("alpha", args.alpha),
            ("save_steps", args.save_steps),
            ("logging_steps", args.logging_steps),
        ] {
            if n == 0 {
                return Err(bad(field, "must be > 0"));
            }
        }
        if args.eval_rows == 0 {
            return Err(bad("eval_rows", "must be > 0"));
        }
        positive("lr", args.lr)?;
        positive("max_grad_norm", args.max_grad_norm)?;
        // The trainer checks the rest (the curve, the warmup, max_steps) when it starts.
        let corpus = Corpus::read(corpus_dir)?;
        let run = args.run.clone().unwrap_or_else(|| {
            format!(
                "{prefix}-{}-{}",
                profile.key.replace('.', "_"),
                &corpus.manifest_sha256[..12]
            )
        });
        safe_ident("run", &run)?;
        Ok(Self {
            args,
            profile,
            base_dir: profile.dir_or(args.base_dir.as_deref()),
            corpus,
            run_dir: args.run_root.join(&run),
            run,
        })
    }

    /// The base weights' sha256 for the loader to check, when it can: it reads
    /// a single `model.safetensors`.
    pub fn checked_base_sha256(&self) -> Option<&'static str> {
        self.profile
            .trainer_checks_sha
            .then_some(self.profile.weights_sha256)
    }

    /// The LoRA targets: the argument's, else the profile's, else the loader's
    /// default for the architecture.
    pub fn lora_target_regex(&self) -> Option<&str> {
        self.args
            .lora_target_regex
            .as_deref()
            .or(self.profile.lora_regex)
    }

    /// The three nodes. Copies the training code into the run directory: its
    /// hash is one of the trainer's arguments.
    pub fn nodes(
        self,
        rows: Rows,
        board: Option<materialize_corpus::Board>,
        t: Training,
        e: Evaluation,
    ) -> Result<Nodes, RecipeError> {
        let a = self.args;
        for (field, n) in [
            ("batch_size", u64::from(t.batch_size)),
            ("grad_accum", u64::from(t.grad_accum)),
            ("min_vram_mib", t.min_vram_mib),
        ] {
            if n == 0 {
                return Err(bad(field, "must be > 0"));
            }
        }
        let code = crate::code::snapshot(&self.run_dir, &t.files)
            .map_err(|e| RecipeError::CompileFailed(format!("copy the training code: {e}")))?;
        let train = set_only(json!({
            "model": t.model,
            "loss": t.loss,
            "step": t.step,
            "optimizer": ingredient("optimizer", "adamw", json!({
                "lr": a.lr, "weight_decay": WEIGHT_DECAY, "param_groups": t.param_groups,
            })),
            "scheduler": ingredient("scheduler", "per_step", json!({
                "schedule": a.lr_scheduler, "warmup_ratio": a.warmup_ratio,
            })),
            "epochs": a.epochs,
            "batch_size": t.batch_size,
            "grad_accum": t.grad_accum,
            "max_steps": a.max_steps,
            "seed": a.seed,
            "device": "cuda",
            "collate": t.collate,
            "code_dirs": [code.dir],
            "code_sha256": code.sha256,
            "shuffle": t.shuffle,
            // A collate returns None for a batch of rows too long for seq_len.
            "skip_none_batches": true,
            "dataset_lazy": true,
            "log_every_steps": a.logging_steps,
            "checkpoint_every_steps": a.save_steps,
            "trainable_only": true,
            "export": t.export,
            "min_vram_mib": t.min_vram_mib,
        }));
        let train = serde_json::from_value(train)
            .map_err(|e| RecipeError::CompileFailed(format!("train_model arguments: {e}")))?;
        Ok(Nodes {
            materialize: materialize_corpus::Args {
                corpus_dir: self.corpus.dir.clone(),
                corpus_manifest_sha256: self.corpus.manifest_sha256,
                run_dir: self.run_dir.clone(),
                rows,
                board,
            },
            train,
            evaluate: evaluate_checkpoint::Args {
                run_dir: self.run_dir,
                enabled: a.evaluate && self.profile.evaluable && e.servable,
                base_dir: self.base_dir,
                corpus_dir: e.corpus_dir.unwrap_or(self.corpus.dir),
                label: self.run,
                rows: a.eval_rows,
                baseline: a.baseline.clone(),
                eval_repo: a.eval_repo.clone(),
                out_root: a.eval_out_root.clone(),
                extra: [e.flags, a.eval_args.clone()].concat(),
                layout: e.layout,
                encoder_dir: e.encoder_dir,
            },
        })
    }
}

/// The arguments of the three stages a recipe wires.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Nodes {
    pub materialize: materialize_corpus::Args,
    pub train: train_model::Args,
    pub evaluate: evaluate_checkpoint::Args,
}

impl Nodes {
    pub(crate) fn plan<A: Serialize>(
        self,
        name: &str,
        args: &A,
    ) -> Result<Plan<(), HfTrainerBackend>, RecipeError> {
        let recipe_args = serde_json::to_value(args)
            .map_err(|e| RecipeError::CompileFailed(format!("serialize args: {e}")))?;
        Ok(Plan::new(name, recipe_args)
            .start(MaterializeCorpus, self.materialize)
            .then(TrainModel, self.train)
            .then(EvaluateCheckpoint, self.evaluate)
            .finish())
    }

    /// The same chain as a plan file (`blut-knightlm plan check FILE`).
    pub fn plan_file(&self, name: &str) -> serde_json::Result<Value> {
        Ok(json!({
            "name": name,
            "nodes": [
                {"stage": "materialize_corpus", "args": serde_json::to_value(&self.materialize)?},
                {"stage": "train_model", "args": serde_json::to_value(&self.train)?},
                {"stage": "evaluate_checkpoint", "args": serde_json::to_value(&self.evaluate)?},
            ],
            "edges": [[0, 1], [1, 2]],
        }))
    }
}
