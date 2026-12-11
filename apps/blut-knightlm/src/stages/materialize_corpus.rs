//! Stage `materialize_corpus`: audited knightlm-lichess-v2 corpus ->
//! `{"prompt","completion"}` JSONL (or the rows [`Rows`] names).
//!
//! The work is `python3 -m knightlm_blut.materialize`: it runs the corpus
//! audit (a failure refuses the stage), then converts every train shard, in
//! manifest order, with `model.prompt.user_text` (the prompt the model is also
//! served with) and the played UCI move. The converted rows are one
//! `dataset.jsonl` in the stage directory, which the engine owns, hashes and
//! restores from its content-addressed cache; the per-shard source and
//! converted hashes go to `receipt.json` and the run ledger.
//!
//! Resume: the converter re-hashes an existing `dataset.jsonl` against its
//! receipt and the corpus/prompt/converter pins and reuses it only on a match.
//! The pins are also in the stage arguments and `code_fingerprint`, so a
//! changed corpus, prompt or converter is a cache miss rather than a stale hit.

use std::path::PathBuf;

use async_trait::async_trait;
use blut::artifacts::DatasetJsonl;
use blut::framework::artifact::ContentHash;
use blut::framework::compat::Compatible;
use blut::framework::error::StageError;
use blut::framework::resource::Resource;
use blut::framework::stage::{Stage, StageContext};
use blut_backends::HfTrainerBackend;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::runctx::{
    io_err, last_json_line, ledger_append, payload_dir, repo_root, run_python, sha256_file,
};

pub struct MaterializeCorpus;
impl Compatible<HfTrainerBackend> for MaterializeCorpus {}

/// What a converted row holds: which trainer reads it.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Rows {
    /// `{"prompt","completion"}`.
    #[default]
    Completion,
    /// The same, and the loss spans (`segments`) of a row that has them: text
    /// the model reads but is not trained to write, such as a tool's result.
    Segments,
    /// The corpus row's own fields that the move head trains on (the packet,
    /// the played move, the reasoning); `model.policy_head.joint` renders the
    /// prompts itself.
    Head,
    /// What `model.encoder.rows` makes of a rules-QA or reasoning row for a
    /// board-encoder arm. Needs [`Args::board`].
    Board,
}

impl Rows {
    /// The value of the converter's `--rows`.
    pub fn flag(self) -> &'static str {
        match self {
            Self::Completion => "completion",
            Self::Segments => "segments",
            Self::Head => "head",
            Self::Board => "board",
        }
    }

    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// What [`Rows::Board`] is converted with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Board {
    /// The arm's prompt kind: `play-enc` (T4) or `play-enc-cgt` (T5).
    pub kind: String,
    /// Convert only the first N train rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    /// `play-enc-cgt` only: the `knightlm` binary that writes the graph text,
    /// and the sha256 it had when the recipe compiled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compiler: Option<Compiler>,
}

/// A `knightlm` binary and its hash, which the stage checks before it runs it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Compiler {
    pub path: PathBuf,
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Args {
    pub corpus_dir: PathBuf,
    /// sha256 of `<corpus_dir>/manifest.json`, read when the recipe compiled.
    /// The converter refuses a corpus whose manifest differs, and it is part
    /// of the cache key.
    pub corpus_manifest_sha256: String,
    /// Run directory whose `ledger.jsonl` receives the per-shard hashes.
    pub run_dir: PathBuf,
    /// What a converted row holds. Left out of the arguments when it is the
    /// default, so the cache keys of earlier plans do not move.
    #[serde(default, skip_serializing_if = "Rows::is_default")]
    pub rows: Rows,
    /// How [`Rows::Board`] rows are converted; nothing for the other rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<Board>,
}

/// The bytes that decide what this stage produces besides its arguments.
pub fn fingerprint_bytes() -> Vec<u8> {
    let mut h = Sha256::new();
    for path in [
        payload_dir().join("knightlm_blut/materialize.py"),
        payload_dir().join("knightlm_blut/common.py"),
        repo_root().join("model/prompt.py"),
        repo_root().join("model/encoder/rows.py"),
        repo_root().join("model/encoder/planes.py"),
    ] {
        h.update(std::fs::read(&path).unwrap_or_default());
    }
    h.finalize().to_vec()
}

#[async_trait]
impl Stage for MaterializeCorpus {
    const NAME: &'static str = "materialize_corpus";
    const SCHEMA: u32 = 1;
    const RESOURCES: &'static [Resource] = &[Resource::Disk];
    type Input = ();
    type Output = DatasetJsonl;
    type Args = Args;

    fn code_fingerprint(&self) -> Option<Vec<u8>> {
        Some(fingerprint_bytes())
    }

    async fn preflight(&self, args: &Args) -> Result<(), StageError> {
        let manifest = args.corpus_dir.join("manifest.json");
        if !manifest.is_file() {
            return Err(StageError::BadInput(format!(
                "no corpus manifest at {}",
                manifest.display()
            )));
        }
        if (args.rows == Rows::Board) != args.board.is_some() {
            return Err(StageError::BadInput(
                "board rows and the `board` settings go together".into(),
            ));
        }
        if let Some(c) = args.board.as_ref().and_then(|b| b.compiler.as_ref()) {
            let found = sha256_file(&c.path).map_err(|e| io_err(&c.path, e))?;
            if found != c.sha256 {
                return Err(StageError::BadInput(format!(
                    "{} has sha256 {found}, not the {} it had when the recipe compiled",
                    c.path.display(),
                    c.sha256
                )));
            }
        }
        Ok(())
    }

    async fn run(
        &self,
        ctx: &StageContext,
        _input: (),
        args: &Args,
    ) -> Result<DatasetJsonl, StageError> {
        let python = std::env::var_os("KNIGHTLM_PYTHON")
            .map_or_else(|| PathBuf::from("python3"), PathBuf::from);
        let mut cmd: Vec<String> = vec![
            "--corpus".into(),
            args.corpus_dir.display().to_string(),
            "--out".into(),
            ctx.stage_dir.display().to_string(),
            "--expect-manifest-sha256".into(),
            args.corpus_manifest_sha256.clone(),
            "--rows".into(),
            args.rows.flag().into(),
        ];
        if let Some(b) = &args.board {
            cmd.extend(["--prompt-kind".into(), b.kind.clone()]);
            if let Some(n) = b.limit {
                cmd.extend(["--limit".into(), n.to_string()]);
            }
            if let Some(c) = &b.compiler {
                cmd.extend(["--knightlm".into(), c.path.display().to_string()]);
            }
        }
        let out = run_python(&python, "knightlm_blut.materialize", &cmd).await?;
        let summary = last_json_line(&out)?;
        let rows = summary["rows"]
            .as_i64()
            .ok_or_else(|| StageError::BadInput("materializer reported no row count".into()))?;
        let dataset = ctx.stage_dir.join("dataset.jsonl");
        let content_hash = ContentHash::hash_file(&dataset).map_err(|e| io_err(&dataset, e))?;
        let receipt_path = ctx.stage_dir.join("receipt.json");
        let receipt: serde_json::Value = serde_json::from_slice(
            &std::fs::read(&receipt_path).map_err(|e| io_err(&receipt_path, e))?,
        )
        .map_err(|e| StageError::BadInput(format!("receipt.json: {e}")))?;
        ledger_append(
            &args.run_dir,
            "materialize_corpus",
            "ok",
            json!({
                "reused": summary["reused"],
                "rows": rows,
                "dataset_sha256": receipt["dataset_sha256"],
                "corpus_manifest_sha256": receipt["corpus_manifest_sha256"],
                "prompt_py_sha256": receipt["prompt_py_sha256"],
                "materializer_sha256": receipt["materializer_sha256"],
                "shards": receipt["shards"],
            }),
        )?;
        Ok(DatasetJsonl {
            path: dataset,
            content_hash,
            n_examples: rows,
        })
    }
}
