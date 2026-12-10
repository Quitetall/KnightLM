//! The `train_model` stage trains KnightLM's move head (arm S1) as the
//! standalone loop does, end to end on the CPU.
//!
//! `model.blut_train.test_parity --prepare` writes the case: the tiny random
//! host as a local snapshot, 50 rows, the stage's arguments
//! (`knightlm_blut.joint.train_model_args`: the KnightLM model, loss, step and
//! collate as `python` ingredients, adamw with the head's `lr_mult`, the
//! `per_step` cosine schedule, windows of 2 micro-batches, 8 steps) and the
//! standalone loop's run (`model.policy_head.joint.train_loop`). This test then
//! runs blut-cookbooks' `train_model` stage on those arguments, with the
//! repository's `model` package (with the tool schemas in
//! `crates/contract/schemas` its prompts read) and `knightlm_blut` copied into
//! a hashed `code_dirs`, and checks that it trained the same way:
//! - every step's loss and LR on the stage's step updates equal the loop's
//!   (the loss is head_weight * head_loss + lm_loss; the LR the one the step
//!   trained at);
//! - the trainable tensors of the stage's `model.pt` hash to the loop's
//!   (`--check`).
//!
//! The trainer runs in its own process, so both Python processes get one CPU
//! thread. `model.blut_train.test_parity` makes the same comparison in one
//! process, metric for metric, in both training modes.
//!
//! Needs a Python with torch, transformers and peft (`uv sync --group ci`):
//! `$KNIGHTLM_TORCH_PYTHON`, else `$BLUT_PYTHON`, else the repository's
//! `.venv`. Without one the test prints why and passes; with
//! `KNIGHTLM_REQUIRE_TORCH_PARITY=1` it fails instead.
#![cfg(unix)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use blut::artifacts::DatasetJsonl;
use blut::framework::StageEvent;
use blut::framework::artifact::ContentHash;
use blut::framework::stage::{Stage, StageContext};
use blut_cookbook_core::stages::train_model::{Args, TrainModel, code_dirs_sha256};
use blut_cookbook_knightlm::runctx::{STANDARD_REV_SHORT, payload_dir, repo_root};

/// One test at a time changes the process environment.
static ENV_LOCK: Mutex<()> = Mutex::new(());

const REQUIRE: &str = "KNIGHTLM_REQUIRE_TORCH_PARITY";

/// A Python that imports torch, transformers and peft.
fn torch_python() -> Option<PathBuf> {
    let candidates = [
        std::env::var_os("KNIGHTLM_TORCH_PYTHON").map(PathBuf::from),
        std::env::var_os("BLUT_PYTHON").map(PathBuf::from),
        Some(repo_root().join(".venv/bin/python")),
    ];
    candidates.into_iter().flatten().find(|python| {
        Command::new(python)
            .args(["-c", "import numpy, peft, torch, transformers"])
            .output()
            .is_ok_and(|out| out.status.success())
    })
}

/// blut-cookbooks' `python` directory (`blut_core`) in cargo's checkout of
/// the rev this crate is built against.
fn cookbook_python() -> Option<PathBuf> {
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")))?;
    std::fs::read_dir(cargo_home.join("git/checkouts"))
        .ok()?
        .flatten()
        .filter(|repo| {
            repo.file_name()
                .to_string_lossy()
                .starts_with("blut-cookbooks-")
        })
        .map(|repo| repo.path().join(STANDARD_REV_SHORT).join("python"))
        .find(|python| python.join("blut_core/trainer.py").is_file())
}

/// Copy a directory tree, without bytecode caches and dot entries.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let text = name.to_string_lossy();
        if text.starts_with('.') || text == "__pycache__" || text.ends_with(".pyc") {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            copy_tree(&path, &to.join(&name));
        } else {
            std::fs::copy(&path, to.join(&name)).unwrap();
        }
    }
}

/// Set environment variables until dropped (`None` removes one).
struct EnvVars(Vec<(&'static str, Option<OsString>)>);

impl EnvVars {
    fn set(vars: &[(&'static str, Option<&std::ffi::OsStr>)]) -> Self {
        let saved = vars
            .iter()
            .map(|(k, _)| (*k, std::env::var_os(k)))
            .collect();
        for (k, v) in vars {
            // SAFETY: the test holds ENV_LOCK while the variables are set.
            unsafe {
                match v {
                    Some(v) => std::env::set_var(k, v),
                    None => std::env::remove_var(k),
                }
            }
        }
        Self(saved)
    }
}

impl Drop for EnvVars {
    fn drop(&mut self) {
        for (k, v) in self.0.drain(..) {
            // SAFETY: as in `set`.
            unsafe {
                match v {
                    Some(v) => std::env::set_var(k, v),
                    None => std::env::remove_var(k),
                }
            }
        }
    }
}

/// `python -m model.blut_train.test_parity ARGS` from the repository; its
/// stdout. Panics with its stderr when it fails.
fn test_parity(python: &Path, pythonpath: &OsString, args: &[&std::ffi::OsStr]) -> String {
    let out = Command::new(python)
        .args(["-m", "model.blut_train.test_parity"])
        .args(args)
        .current_dir(repo_root())
        .env("PYTHONPATH", pythonpath)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "model.blut_train.test_parity {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn read_json(path: &Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn train_model_trains_the_move_head_as_the_standalone_loop_does() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let Some(python) = torch_python() else {
        let why = "no Python with torch, transformers and peft: set KNIGHTLM_TORCH_PYTHON \
                   (uv sync --group ci makes .venv/bin/python)";
        assert!(
            std::env::var_os(REQUIRE).is_none(),
            "{REQUIRE} is set and {why}"
        );
        eprintln!("SKIPPED: {why}; {REQUIRE}=1 makes this a failure");
        return;
    };
    let cookbook = cookbook_python().unwrap_or_else(|| {
        panic!("blut-cookbooks python at {STANDARD_REV_SHORT} is not in cargo's git checkouts")
    });
    let td = tempfile::tempdir().unwrap();
    let root = td.path();
    let hf_home = root.join("hf");
    let jobs = root.join("jobs");
    let data = root.join("data");
    // The fake processor's module (model.policy_head.test_joint) looks for the
    // trainer's image-text data module when it is imported, through the
    // Cargo.toml of the checkout it sits in; the code copy has none, so name a
    // directory without the module and it takes the CI stand-in.
    let no_backend = root.join("no-hf-backend");
    std::fs::create_dir_all(&no_backend).unwrap();
    let _env = EnvVars::set(&[
        ("BLUT_PYTHON", Some(python.as_os_str())),
        ("PYTHONPATH", Some(cookbook.as_os_str())),
        ("BLUT_NO_CONTAIN", Some("1".as_ref())),
        ("BLUT_CHECKPOINT_DIR", None),
        ("BLUT_RESUME", None),
        ("BLUT_HF_PYTHON_DIR", Some(no_backend.as_os_str())),
        ("BLUT_CORE_PYTHON_DIR", None),
        ("OMP_NUM_THREADS", Some("1".as_ref())),
        ("MKL_NUM_THREADS", Some("1".as_ref())),
        ("PYTHONDONTWRITEBYTECODE", Some("1".as_ref())),
        ("HF_HOME", Some(hf_home.as_os_str())),
        ("HF_HUB_OFFLINE", Some("1".as_ref())),
        ("LAMU_TRAIN_JOBS_DIR", Some(jobs.as_os_str())),
        ("LAMU_TRAIN_DATA_DIR", Some(data.as_os_str())),
    ]);
    let pythonpath = std::env::join_paths([repo_root(), payload_dir(), cookbook.clone()]).unwrap();

    // The case, and the standalone loop's run of it.
    let case = root.join("case");
    test_parity(
        &python,
        &pythonpath,
        &[
            "--prepare".as_ref(),
            case.as_os_str(),
            "--case".as_ref(),
            "joint".as_ref(),
        ],
    );
    let native = read_json(&case.join("native.json"));
    assert_eq!(
        native["steps"].as_array().map(Vec::len),
        Some(8),
        "{native}"
    );

    // The code the stage runs, hashed into the arguments: the `model` package,
    // the tool schemas its prompts read, and this crate's payload.
    let code = root.join("code");
    for rel in ["model", "crates/contract/schemas"] {
        copy_tree(&repo_root().join(rel), &code.join(rel));
    }
    copy_tree(
        &payload_dir().join("knightlm_blut"),
        &code.join("knightlm_blut"),
    );
    let mut args = read_json(&case.join("args.json"));
    args["code_dirs"] = serde_json::json!([code]);
    args["code_sha256"] = code_dirs_sha256(std::slice::from_ref(&code))
        .unwrap()
        .into();
    let args: Args = serde_json::from_value(args).unwrap();

    let job_dir = root.join("job");
    let ctx = StageContext::for_test(job_dir.clone(), job_dir.join("stage"));
    std::fs::create_dir_all(&ctx.stage_dir).unwrap();
    let mut updates = ctx.status_tx.subscribe();
    let rows = case.join("train.jsonl");
    let dataset = DatasetJsonl {
        content_hash: ContentHash::hash_file(&rows).unwrap(),
        path: rows,
        n_examples: 50,
    };
    let checkpoint = TrainModel
        .run(&ctx, dataset, &args)
        .await
        .expect("train_model trains on the CPU");
    assert!(
        checkpoint.final_loss.is_some_and(f32::is_finite),
        "{checkpoint:?}"
    );

    // Each step's loss and LR, as the stage forwarded them.
    let mut steps = Vec::new();
    while let Ok(event) = updates.try_recv() {
        if let StageEvent::StageStep { update, .. } = event
            && update["kind"] == "step"
        {
            steps.push(serde_json::json!({
                "step": update["step"],
                "loss": update["loss"],
                "lr": update["lr"],
            }));
        }
    }
    assert_eq!(
        serde_json::Value::Array(steps),
        native["steps"],
        "the stage's steps differ from the standalone loop's"
    );

    // The trained adapter and head.
    let model_pt = checkpoint.path.join("model.pt");
    let out = test_parity(
        &python,
        &pythonpath,
        &[
            "--check".as_ref(),
            case.as_os_str(),
            "--checkpoint".as_ref(),
            model_pt.as_os_str(),
        ],
    );
    let got: serde_json::Value = serde_json::from_str(out.lines().last().unwrap()).unwrap();
    assert_eq!(got["weights_sha256"], native["weights_sha256"]);
}
