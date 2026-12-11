//! Stage `evaluate_checkpoint`: score the produced adapter with the external
//! evaluation harness and put the scorecard's location in the run ledger.
//!
//! It runs `python -m knightlm_blut.evaluate`, which calls KnightLM's
//! `python -m model.eval.run --predictor knightlm_blut.predictor:factory`
//! (base weights + this run's adapter, loaded as the model is served) on the
//! Run 1 holdout, and, given a baseline scorecard directory, `python -m
//! model.eval.compare BASELINE NEW`. The harness writes
//! `eval-<label>-<UTC>/scorecard.json` under the artifact store; nothing here
//! reduces it to a single score.
//!
//! The harness is an external command: when it is not present in the checkout
//! the stage records `skipped` with the reason and passes the checkpoint on, so
//! training and registration still work. A harness that is present and fails
//! fails the stage.
//!
//! The adapter is the checkpoint directory itself after `hf_sft_train`; after
//! `train_model` it is in the checkpoint's `export/` ([`Layout`]). A move head
//! is scored with the `play-head` prompt and the harness's `--move-head` axis,
//! a board-encoder arm with its encoder and projector and a `play-enc*` prompt.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use blut::artifacts::HfCheckpoint;
use blut::framework::compat::Compatible;
use blut::framework::error::StageError;
use blut::framework::resource::Resource;
use blut::framework::stage::{Stage, StageContext};
use blut_backends::HfTrainerBackend;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::runctx::{image_text_python, ledger_append, run_python};

pub struct EvaluateCheckpoint;
impl Compatible<HfTrainerBackend> for EvaluateCheckpoint {}

/// Where the trained weights are in the checkpoint.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Layout {
    /// The checkpoint directory is the adapter (`hf_sft_train`).
    #[default]
    Adapter,
    /// `export/` is the adapter (`train_model` with the `save_adapter` export).
    ExportedAdapter,
    /// `export/head/` is a move head and `export/adapter/` the adapter it was
    /// trained with (`knightlm_blut.joint:build_export`, joint mode).
    ExportedHead,
    /// `export/head/` is a move head trained on the base without an adapter.
    ExportedHeadOnly,
    /// `export/projector/` is a board projector for [`Args::encoder_dir`] and
    /// `export/adapter/` the adapter it was trained with
    /// (`knightlm_blut.task:build_export`, joint mode).
    ExportedBoard,
    /// `export/projector/` is a board projector trained on the frozen base.
    ExportedProjector,
}

/// The trained directories in a checkpoint, each where the layout has one.
#[derive(Debug, Default, PartialEq, Eq)]
struct Dirs {
    adapter: Option<PathBuf>,
    head: Option<PathBuf>,
    projector: Option<PathBuf>,
}

impl Layout {
    fn dirs(self, checkpoint: &Path) -> Dirs {
        let export = checkpoint.join("export");
        let sub = |name: &str| Some(export.join(name));
        let none = Dirs::default();
        match self {
            Self::Adapter => Dirs {
                adapter: Some(checkpoint.to_path_buf()),
                ..none
            },
            Self::ExportedAdapter => Dirs {
                adapter: Some(export),
                ..none
            },
            Self::ExportedHead => Dirs {
                adapter: sub("adapter"),
                head: sub("head"),
                ..none
            },
            Self::ExportedHeadOnly => Dirs {
                head: sub("head"),
                ..none
            },
            Self::ExportedBoard => Dirs {
                adapter: sub("adapter"),
                projector: sub("projector"),
                ..none
            },
            Self::ExportedProjector => Dirs {
                projector: sub("projector"),
                ..none
            },
        }
    }

    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Args {
    pub run_dir: PathBuf,
    /// False to record `skipped`: evaluation was turned off, or the serving
    /// predictor cannot load the base or speak the corpus's prompt kind.
    pub enabled: bool,
    pub base_dir: PathBuf,
    pub corpus_dir: PathBuf,
    pub label: String,
    /// First N holdout rows (manifest shard order).
    pub rows: u64,
    /// Scorecard directory of the model to compare against.
    #[serde(default)]
    pub baseline: Option<PathBuf>,
    /// Checkout that provides `model.eval` (default: this KnightLM checkout).
    #[serde(default)]
    pub eval_repo: Option<PathBuf>,
    /// Where the harness writes `eval-<label>-<UTC>/` (default: its keep dir).
    #[serde(default)]
    pub out_root: Option<PathBuf>,
    /// Extra `model.eval.run` flags, e.g. `["--no-stockfish", "--no-tactics"]`.
    #[serde(default)]
    pub extra: Vec<String>,
    /// Where the trained weights are in the checkpoint. Left out of the
    /// arguments when it is the default, so earlier plans' cache keys do not
    /// move.
    #[serde(default, skip_serializing_if = "Layout::is_default")]
    pub layout: Layout,
    /// The frozen board encoder the projector reads, for the board layouts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoder_dir: Option<PathBuf>,
}

pub fn eval_python() -> PathBuf {
    std::env::var_os("KNIGHTLM_EVAL_PYTHON").map_or_else(image_text_python, PathBuf::from)
}

#[async_trait]
impl Stage for EvaluateCheckpoint {
    const NAME: &'static str = "evaluate_checkpoint";
    const SCHEMA: u32 = 1;
    const RESOURCES: &'static [Resource] = &[Resource::Gpu];
    const DETERMINISTIC: bool = false;
    type Input = HfCheckpoint;
    type Output = HfCheckpoint;
    type Args = Args;

    async fn run(
        &self,
        _ctx: &StageContext,
        input: HfCheckpoint,
        args: &Args,
    ) -> Result<HfCheckpoint, StageError> {
        if !args.enabled {
            ledger_append(
                &args.run_dir,
                "evaluate_checkpoint",
                "skipped",
                json!({"reason": "evaluation is off for this run: it was turned off, or the serving \
                                  predictor cannot load the base or speak the corpus's prompt kind"}),
            )?;
            return Ok(input);
        }
        let mut cmd = vec![
            "--base-dir".to_string(),
            args.base_dir.display().to_string(),
            "--corpus".into(),
            args.corpus_dir.display().to_string(),
            "--label".into(),
            args.label.clone(),
            "--rows".into(),
            args.rows.to_string(),
        ];
        let dirs = args.layout.dirs(&input.path);
        if dirs.projector.is_some() != args.encoder_dir.is_some() {
            return Err(StageError::BadInput(
                "a board layout and encoder_dir go together".into(),
            ));
        }
        for (flag, dir) in [
            ("--adapter", dirs.adapter),
            ("--head", dirs.head),
            ("--encoder", args.encoder_dir.clone()),
            ("--projector", dirs.projector),
        ] {
            if let Some(dir) = dir {
                cmd.extend([flag.into(), dir.display().to_string()]);
            }
        }
        if let Some(b) = &args.baseline {
            cmd.extend(["--compare".into(), b.display().to_string()]);
        }
        if let Some(r) = &args.eval_repo {
            cmd.extend(["--eval-repo".into(), r.display().to_string()]);
        }
        if let Some(r) = &args.out_root {
            cmd.extend(["--out-root".into(), r.display().to_string()]);
        }
        if !args.extra.is_empty() {
            cmd.push("--".into());
            cmd.extend(args.extra.iter().cloned());
        }
        let result = match run_python(&eval_python(), "knightlm_blut.evaluate", &cmd).await {
            Ok(out) => crate::runctx::last_json_line(&out)?,
            Err(e) => {
                ledger_append(
                    &args.run_dir,
                    "evaluate_checkpoint",
                    "failed",
                    json!({"error": e.to_string()}),
                )?;
                return Err(e);
            }
        };
        let status = result["status"].as_str().unwrap_or("ok").to_string();
        ledger_append(&args.run_dir, "evaluate_checkpoint", &status, result)?;
        Ok(input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_places_what_was_trained() {
        let at = |p: &str| (!p.is_empty()).then(|| PathBuf::from(p));
        for (layout, adapter, head, projector) in [
            (Layout::Adapter, "/c", "", ""),
            (Layout::ExportedAdapter, "/c/export", "", ""),
            (
                Layout::ExportedHead,
                "/c/export/adapter",
                "/c/export/head",
                "",
            ),
            (Layout::ExportedHeadOnly, "", "/c/export/head", ""),
            (
                Layout::ExportedBoard,
                "/c/export/adapter",
                "",
                "/c/export/projector",
            ),
            (Layout::ExportedProjector, "", "", "/c/export/projector"),
        ] {
            let want = Dirs {
                adapter: at(adapter),
                head: at(head),
                projector: at(projector),
            };
            assert_eq!(layout.dirs(Path::new("/c")), want);
        }
    }
}
