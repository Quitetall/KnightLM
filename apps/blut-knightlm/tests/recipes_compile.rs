//! `knightlm_head` and `knightlm_board` compile to plans the binary accepts:
//! `blut-knightlm plan check` on each recipe's three nodes, the arguments'
//! serde round trip, the build identity in every cache key, and what the
//! trainer node asks for (code hash, schedule, learning rates, checkpoints,
//! export, VRAM).

use std::path::{Path, PathBuf};
use std::process::Command;

use blut::framework::error::RecipeError;
use blut::framework::stage::Stage;
use blut::recipes::recipe::Recipe;
use blut_cookbook_core::stages::TrainModel;
use blut_cookbook_core::stages::train_model::code_dirs_sha256;
use blut_cookbook_knightlm::recipes::shared::Nodes;
use blut_cookbook_knightlm::recipes::{KnightlmBoard, KnightlmHead, knightlm_board, knightlm_head};
use blut_cookbook_knightlm::{binary_registry, identity};
use serde_json::{Value, json};

const REASONING_V1: &str = "knightlm-lichess-v2-reasoning-v1";
const REASONING_V2: &str = "knightlm-lichess-v2-reasoning-v2";

/// A corpus directory holding only a manifest, which is all compiling reads.
fn corpus(root: &Path, manifest: Value) -> PathBuf {
    let dir = root.join("corpus");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    dir
}

/// Recipe arguments for a corpus under `root`, with `extra` on top.
fn raw(root: &Path, manifest: Value, extra: Value) -> Value {
    let mut args = json!({"corpus_dir": corpus(root, manifest), "run_root": root.join("runs")});
    args.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    args
}

fn head(root: &Path, format: &str, extra: Value) -> Result<Nodes, RecipeError> {
    let args = raw(root, json!({"format": format}), extra);
    knightlm_head::nodes(&serde_json::from_value(args).unwrap())
}

fn board(root: &Path, manifest: Value, extra: Value) -> Result<Nodes, RecipeError> {
    knightlm_board::nodes(&serde_json::from_value(raw(root, manifest, extra)).unwrap())
}

/// `blut-knightlm ARGS` with every state directory under `root`.
fn blut(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_blut-knightlm"))
        .args(args)
        .env("HOME", root)
        .env("XDG_DATA_HOME", root.join("xdg-data"))
        .env("XDG_CONFIG_HOME", root.join("xdg-config"))
        .env("XDG_STATE_HOME", root.join("xdg-state"))
        .env("XDG_CACHE_HOME", root.join("xdg-cache"))
        .env("XDG_RUNTIME_DIR", root.join("xdg-run"))
        .env("BLUT_ADMISSION_DIR", root.join("admission"))
        .env("BLUT_BROKER_CONFIG", root.join("broker.toml"))
        .env("BLUT_REGISTRY_DB", root.join("registry.db"))
        .env("LAMU_TRAIN_JOBS_DIR", root.join("jobs"))
        .env("LAMU_TRAIN_DATA_DIR", root.join("data"))
        .output()
        .unwrap()
}

/// `plan check` on a plan file; its JSON verdict.
fn plan_check(root: &Path, plan: &Value) -> Result<Value, String> {
    let file = root.join("plan.json");
    std::fs::write(&file, plan.to_string()).unwrap();
    let out = blut(root, &["plan", "check", file.to_str().unwrap(), "--json"]);
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let text = String::from_utf8(out.stdout).unwrap();
    Ok(serde_json::from_str(text.trim()).unwrap())
}

#[test]
fn plan_check_accepts_both_recipes() {
    for recipe in [KnightlmHead::NAME, KnightlmBoard::NAME] {
        let td = tempfile::tempdir().unwrap();
        let nodes = match recipe {
            KnightlmHead::NAME => head(td.path(), REASONING_V1, json!({})),
            _ => board(
                td.path(),
                json!({"format": "knightlm-lichess-v2"}),
                json!({}),
            ),
        }
        .unwrap();
        let plan = nodes.plan_file(recipe).unwrap();
        let verdict = plan_check(td.path(), &plan).unwrap();
        assert_eq!(verdict["accepted"], true, "{verdict}");
        assert_eq!(verdict["nodes"], 3, "{verdict}");

        // The check reads the arguments: one it does not know is refused.
        let mut wrong = plan.clone();
        wrong["nodes"][1]["args"]["only_trainable"] = true.into();
        let refused = plan_check(td.path(), &wrong).unwrap_err();
        assert!(refused.contains("only_trainable"), "{refused}");
    }
}

/// The registered recipe compiles to the same three stages, from the raw
/// arguments the CLI passes.
#[test]
fn both_recipes_compile_from_raw_arguments() {
    let registry = binary_registry();
    for recipe in [KnightlmHead::NAME, KnightlmBoard::NAME] {
        let td = tempfile::tempdir().unwrap();
        let args = raw(td.path(), json!({"format": REASONING_V1}), json!({}));
        let def = registry.find(recipe).unwrap();
        let plan = (def.compile_fn)(args.clone()).unwrap();
        assert_eq!((plan.n_nodes(), plan.n_edges()), (3, 2), "{recipe}");

        let mut typo = args;
        typo["min_vram"] = 1.into();
        let e = (def.compile_fn)(typo).err().unwrap().to_string();
        assert!(e.contains("min_vram"), "{e}");
    }
}

#[test]
fn arguments_round_trip_through_serde() {
    fn round_trip<T>(value: &T) -> T
    where
        T: serde::Serialize + serde::de::DeserializeOwned,
    {
        let json = serde_json::to_value(value).unwrap();
        let back: T = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), json);
        back
    }
    let td = tempfile::tempdir().unwrap();
    let extra = json!({"lr": 1e-4, "max_steps": 100, "run": "r1", "eval_args": ["--no-stockfish"]});
    let args = raw(td.path(), json!({"format": REASONING_V1}), extra);
    let h: knightlm_head::Args = serde_json::from_value(args.clone()).unwrap();
    assert_eq!(round_trip(&h), h);
    let b: knightlm_board::Args = serde_json::from_value(args).unwrap();
    assert_eq!(round_trip(&b), b);
    for nodes in [knightlm_head::nodes(&h), knightlm_board::nodes(&b)] {
        let nodes = nodes.unwrap();
        round_trip(&nodes.materialize);
        round_trip(&nodes.train);
        round_trip(&nodes.evaluate);
    }
}

/// Every stage cache key of the binary carries the KnightLM build and the two
/// cookbooks' builds whose stages the recipes wire.
#[test]
fn the_code_identity_includes_the_knightlm_build() {
    let code = binary_registry().code_identity();
    assert!(code.cookbooks.contains(&identity()), "{code}");
    assert_eq!(code.cookbooks.len(), 3, "{code}");
    assert!(code.unidentified.is_empty(), "{code}");
}

/// The trainer's code is a copy whose hash is in the node's arguments: the
/// same for the same code, another one when the collate's settings change.
#[test]
fn the_code_copy_matches_its_hash() {
    let td = tempfile::tempdir().unwrap();
    let v2 = || json!({"format": "knightlm-lichess-v2"});
    let train = board(td.path(), v2(), json!({})).unwrap().train;
    let sha = train.code_sha256.clone().unwrap();
    assert_eq!(code_dirs_sha256(&train.code_dirs).unwrap(), sha);
    let settings = std::fs::read_to_string(train.code_dirs[0].join("knightlm_blut/board.json"));
    let settings: Value = serde_json::from_str(&settings.unwrap()).unwrap();
    assert_eq!(settings["seq_len"], 2048);
    assert_eq!(settings["long_rows"], "drop_row");

    let again = board(td.path(), v2(), json!({})).unwrap().train;
    assert_eq!(again.code_sha256.as_ref(), Some(&sha));
    let other = board(td.path(), v2(), json!({"seq_len": 1024}));
    assert_ne!(other.unwrap().train.code_sha256, Some(sha));
}

#[test]
fn the_head_node_trains_the_joint_loop() {
    let td = tempfile::tempdir().unwrap();
    let nodes = head(td.path(), REASONING_V1, json!({"max_steps": 100})).unwrap();
    let train = &nodes.train;
    assert_eq!(train.scheduler.name, "per_step");
    assert_eq!(
        train.optimizer.config["param_groups"],
        json!([{"match": "head.", "lr_mult": 10.0}])
    );
    assert_eq!(train.model.config["kwargs"]["mode"], "joint");
    assert_eq!(train.trainable_only, Some(true));
    assert_eq!(train.max_steps, Some(100));
    let export = train.export.as_ref().unwrap();
    assert_eq!(export.config["target"], "knightlm_blut.joint:build_export");
    assert_eq!(
        TrainModel.gpu_request(train).min_vram_mib,
        knightlm_head::DEFAULT_MIN_VRAM_MIB
    );
    let evaluate = serde_json::to_value(&nodes.evaluate).unwrap();
    assert_eq!(evaluate["layout"], "exported_head");
    assert_eq!(
        serde_json::to_value(&nodes.materialize).unwrap()["rows"],
        "head"
    );

    // The head alone, on a corpus without a reasoning.
    let alone = head(
        td.path(),
        "knightlm-lichess-v2",
        json!({"mode": "head-only"}),
    )
    .unwrap();
    let evaluate = serde_json::to_value(&alone.evaluate).unwrap();
    assert_eq!(evaluate["layout"], "exported_head_only");
}

/// What only evaluation reads is not in the trainer's arguments, so changing it
/// does not train again.
#[test]
fn evaluation_arguments_leave_the_training_key_alone() {
    let td = tempfile::tempdir().unwrap();
    let eval = json!({"eval_rows": 7, "eval_args": ["--no-tactics"]});
    let train = |nodes: Result<Nodes, _>| serde_json::to_value(nodes.unwrap().train).unwrap();
    assert_eq!(
        train(head(td.path(), REASONING_V1, json!({}))),
        train(head(td.path(), REASONING_V1, eval.clone()))
    );
    let v2 = || json!({"format": "knightlm-lichess-v2"});
    assert_eq!(
        train(board(td.path(), v2(), json!({}))),
        train(board(td.path(), v2(), eval))
    );
}

#[test]
fn the_board_node_trains_the_stock_image_text_lora() {
    let td = tempfile::tempdir().unwrap();
    let v2 = json!({"format": "knightlm-lichess-v2"});
    let nodes = board(td.path(), v2, json!({})).unwrap();
    let train = &nodes.train;
    assert_eq!(train.model.name, "hf_image_text_lora");
    assert_eq!(train.step.name, "token_weighted");
    assert_eq!(train.scheduler.name, "per_step");
    assert_eq!(
        train.collate.as_deref(),
        Some("knightlm_blut.board:collate")
    );
    assert_eq!(train.export.as_ref().unwrap().name, "save_adapter");
    assert_eq!(train.trainable_only, Some(true));
    assert_eq!((train.batch_size, train.grad_accum), (4, Some(8)));
    assert_eq!(
        TrainModel.gpu_request(train).min_vram_mib,
        knightlm_board::DEFAULT_MIN_VRAM_MIB
    );
    let materialize = serde_json::to_value(&nodes.materialize).unwrap();
    assert_eq!(materialize["rows"], "segments");
}

/// The adapter is scored on the prompt it was trained on; the prompt the
/// serving predictor cannot answer turns evaluation off.
#[test]
fn the_board_evaluation_speaks_the_corpus_prompt() {
    let td = tempfile::tempdir().unwrap();
    let cases = [
        (json!({"format": "knightlm-lichess-v2"}), "move", true),
        (json!({"format": REASONING_V1}), "play", true),
        (
            json!({"format": REASONING_V2, "prompt_kind": "play"}),
            "play",
            true,
        ),
        (
            json!({"format": REASONING_V2, "prompt_kind": "play-reads"}),
            "play-reads",
            false,
        ),
    ];
    for (manifest, kind, enabled) in cases {
        let evaluate = board(td.path(), manifest, json!({})).unwrap().evaluate;
        assert_eq!(evaluate.extra, ["--prompt-kind", kind]);
        assert_eq!(evaluate.enabled, enabled, "{kind}");
    }
}

#[test]
fn arguments_that_cannot_train_are_refused() {
    let td = tempfile::tempdir().unwrap();
    let field = |e: RecipeError| match e {
        RecipeError::InvalidArgs { field, .. } => field.unwrap(),
        other => panic!("{other}"),
    };
    for (extra, want) in [
        (json!({"mode": "adapter"}), "mode"),
        (json!({"head_lr_mult": 0.0}), "head_lr_mult"),
        (json!({"head_weight": -1.0}), "head_weight"),
        (json!({"lr": 0.0}), "lr"),
        (json!({"epochs": 0}), "epochs"),
        (json!({"batch_size": 0}), "batch_size"),
        (json!({"min_vram_mib": 0}), "min_vram_mib"),
        (json!({"run": "../escape"}), "run"),
        (json!({"run_root": "/x/../y"}), "run_root"),
        (json!({"base": "gpt"}), "base"),
        (json!({"base": "smolvlm-500m-ctok1"}), "base"),
    ] {
        let e = head(td.path(), REASONING_V1, extra).unwrap_err();
        assert_eq!(field(e), want);
    }
    // The joint loss needs a reasoning on every row; rules QA has no move to train on.
    for (format, mode) in [
        ("knightlm-lichess-v2", "joint"),
        ("knightlm-s0-rules-qa-v2", "head-only"),
    ] {
        let e = head(td.path(), format, json!({"mode": mode})).unwrap_err();
        assert_eq!(field(e), "corpus_dir");
    }
    let v2 = json!({"format": "knightlm-lichess-v2"});
    let e = board(td.path(), v2, json!({"long_rows": "truncate"})).unwrap_err();
    assert_eq!(field(e), "long_rows");
    let e = board(td.path(), json!({}), json!({})).unwrap_err();
    assert_eq!(field(e), "corpus_dir");
}
