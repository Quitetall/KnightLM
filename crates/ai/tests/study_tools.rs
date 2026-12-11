//! Study authoring over the tool host: create, add chapters and boards, reorder,
//! write text, publish — and the refusals that make publishing mean something.

use rbc_ai::agent::ToolHost;
use rbc_ai::board::BoardWriteHost;
use rbc_ai::protocol::{ToolCall, ToolResult, result_code};
use rbc_ai::reads::ReadHost;

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

fn call(host: &mut BoardWriteHost<'_>, name: &str, arguments: serde_json::Value) -> ToolResult {
    ToolHost::call(host, &ToolCall::new("c1", name, arguments))
}

fn data(result: &ToolResult) -> &serde_json::Value {
    result.data.as_ref().expect("a result carries data")
}

#[test]
fn a_study_is_authored_end_to_end_over_the_tools() {
    let db = rbc_db::Db::open_memory().expect("db");
    let mut host = BoardWriteHost::new(&db, "test");

    let created = call(
        &mut host,
        "create_study",
        serde_json::json!({"title": "Ruy Lopez", "description": "a study"}),
    );
    assert!(created.ok, "{}", created.summary);
    let study_id = data(&created)["study_id"].as_str().expect("id").to_string();

    let first = call(
        &mut host,
        "add_chapter",
        serde_json::json!({"study_id": study_id, "title": "Morphy", "fen": START}),
    );
    assert!(first.ok, "{}", first.summary);
    let first_chapter = data(&first)["chapter_id"]
        .as_str()
        .expect("chapter")
        .to_string();

    let second = call(
        &mut host,
        "add_chapter",
        serde_json::json!({"study_id": study_id, "title": "Berlin", "fen": START}),
    );
    assert!(second.ok, "{}", second.summary);

    // A board lands inside a chapter and comes back with its own revision.
    let board = call(
        &mut host,
        "add_board_to_chapter",
        serde_json::json!({
            "study_id": study_id, "chapter_id": first_chapter,
            "title": "Main line", "fen": START
        }),
    );
    assert!(board.ok, "{}", board.summary);
    assert_eq!(data(&board)["revision"], serde_json::json!(1));

    // Notes go on a chapter, and the description on the study.
    let notes = call(
        &mut host,
        "write_study_text",
        serde_json::json!({"study_id": study_id, "chapter_id": first_chapter, "markdown": "## Plan"}),
    );
    assert!(notes.ok, "{}", notes.summary);
    let chapters = db.chapters(&study_id).expect("chapters");
    assert_eq!(chapters[0].notes_md, "## Plan");

    let description = call(
        &mut host,
        "write_study_text",
        serde_json::json!({"study_id": study_id, "markdown": "An introduction"}),
    );
    assert!(description.ok, "{}", description.summary);
    assert_eq!(
        db.study(&study_id)
            .expect("study")
            .expect("present")
            .description_md,
        "An introduction"
    );

    // Reorder, and the order sticks.
    let ids: Vec<String> = chapters.iter().map(|c| c.id.clone()).collect();
    let reversed: Vec<String> = ids.iter().rev().cloned().collect();
    let reordered = call(
        &mut host,
        "reorder_chapters",
        serde_json::json!({"study_id": study_id, "chapter_ids": reversed}),
    );
    assert!(reordered.ok, "{}", reordered.summary);
    let after = db.chapters(&study_id).expect("chapters");
    assert_eq!(after[0].id, ids[1], "the second chapter is first now");

    // Reading one chapter back works, and an unknown one is not found.
    let read = call(
        &mut host,
        "get_chapter",
        serde_json::json!({"study_id": study_id, "chapter_id": first_chapter}),
    );
    assert!(read.ok, "{}", read.summary);
    let missing = call(
        &mut host,
        "get_chapter",
        serde_json::json!({"study_id": study_id, "chapter_id": "nope"}),
    );
    assert_eq!(missing.code, result_code::NOT_FOUND);
}

#[test]
fn publishing_a_study_closes_it_to_further_writes() {
    let db = rbc_db::Db::open_memory().expect("db");
    let mut host = BoardWriteHost::new(&db, "test");
    let created = call(
        &mut host,
        "create_study",
        serde_json::json!({"title": "Published", "description": ""}),
    );
    let study_id = data(&created)["study_id"].as_str().expect("id").to_string();
    call(
        &mut host,
        "add_chapter",
        serde_json::json!({"study_id": study_id, "title": "One", "fen": START}),
    );

    let published = call(
        &mut host,
        "publish_study",
        serde_json::json!({"study_id": study_id, "expected_version": 1}),
    );
    assert!(published.ok, "{}", published.summary);
    assert_eq!(data(&published)["version"], serde_json::json!(2));

    // Every write is refused now, and the refusal says why and what to do.
    for (name, arguments) in [
        (
            "add_chapter",
            serde_json::json!({"study_id": study_id, "title": "Two", "fen": START}),
        ),
        (
            "write_study_text",
            serde_json::json!({"study_id": study_id, "markdown": "later"}),
        ),
        (
            "reorder_chapters",
            serde_json::json!({"study_id": study_id, "chapter_ids": []}),
        ),
        (
            "publish_study",
            serde_json::json!({"study_id": study_id, "expected_version": 2}),
        ),
    ] {
        let refusal = call(&mut host, name, arguments);
        assert!(!refusal.ok, "{name} must be refused on a published study");
        assert_eq!(
            refusal.code,
            result_code::CONFLICT,
            "{name}: {}",
            refusal.summary
        );
        assert!(
            refusal.summary.contains("copy"),
            "{name} must offer a way forward: {}",
            refusal.summary
        );
    }
}

#[test]
fn a_board_in_a_published_study_can_only_be_copied_out_of_it() {
    let db = rbc_db::Db::open_memory().expect("db");
    let mut host = BoardWriteHost::new(&db, "test");
    let study = db.create_study("Published", "").expect("study");
    let (_, board) = db
        .add_chapter(&study.id, "One", START, "")
        .expect("chapter");
    db.publish_study(&study.id, study.current_version)
        .expect("published");

    let beside = call(
        &mut host,
        "copy_board",
        serde_json::json!({"board_id": board.id}),
    );
    assert_eq!(beside.code, result_code::CONFLICT, "{}", beside.summary);
    let locked = call(
        &mut host,
        "lock_board",
        serde_json::json!({"board_id": board.id}),
    );
    assert_eq!(
        locked.code,
        result_code::COPY_REQUIRED,
        "{}",
        locked.summary
    );

    let workspace = db.create_workspace("Mine", "analysis").expect("workspace");
    let copied = call(
        &mut host,
        "copy_board",
        serde_json::json!({"board_id": board.id, "workspace_id": workspace.id}),
    );
    assert!(copied.ok, "{}", copied.summary);
}

#[test]
fn a_study_write_needs_an_id_and_a_title() {
    let db = rbc_db::Db::open_memory().expect("db");
    let mut host = BoardWriteHost::new(&db, "test");
    let no_id = call(&mut host, "add_chapter", serde_json::json!({"title": "x"}));
    assert_eq!(no_id.code, result_code::INVALID_ARGUMENTS);
    let unknown = call(
        &mut host,
        "add_chapter",
        serde_json::json!({"study_id": "nope", "title": "x"}),
    );
    assert_eq!(unknown.code, result_code::NOT_FOUND);
}

#[test]
fn every_advertised_tool_is_answered() {
    // A tool in tools/list that answers "no tool called" is worse than one that
    // is absent: a client has no way to tell before it tries.
    let db = rbc_db::Db::open_memory().expect("db");
    let mut boards = BoardWriteHost::new(&db, "test");
    let mut reads = ReadHost::new(&db);
    for spec in rbc_ai::tools::ToolRegistry::builtin().iter() {
        // The app answers this one itself, from its approval queue.
        if spec.name == "approval_status" {
            continue;
        }
        let call = ToolCall::new("c1", spec.name.clone(), serde_json::json!({}));
        let result = if boards.serves(&spec.name) {
            boards.call(&call)
        } else {
            reads.call(&call)
        };
        assert!(
            !result.summary.starts_with("no tool called"),
            "{}",
            result.summary
        );
    }
}

#[test]
fn a_board_or_study_tool_knows_every_argument_its_schema_declares() {
    let db = rbc_db::Db::open_memory().expect("db");
    let mut host = BoardWriteHost::new(&db, "test");
    let mut checked = 0;
    for spec in rbc_ai::tools::ToolRegistry::builtin().iter() {
        if !host.serves(&spec.name) {
            continue;
        }
        let every_argument: serde_json::Map<String, serde_json::Value> =
            spec.parameters["properties"]
                .as_object()
                .expect("properties")
                .iter()
                .map(|(name, property)| {
                    let sample = match property["type"].as_str() {
                        Some("integer") => serde_json::json!(1),
                        Some("array") => serde_json::json!(["x"]),
                        _ => serde_json::json!("x"),
                    };
                    (name.clone(), sample)
                })
                .collect();
        let result = call(&mut host, &spec.name, every_argument.into());
        assert!(
            !result.summary.starts_with("invalid arguments"),
            "{}: {}",
            spec.name,
            result.summary
        );
        checked += 1;
    }
    assert!(checked > 0, "the host serves no tool");
}

#[test]
fn a_chapter_starts_from_the_position_it_was_given() {
    let db = rbc_db::Db::open_memory().expect("db");
    let mut host = BoardWriteHost::new(&db, "test");
    let created = call(
        &mut host,
        "create_study",
        serde_json::json!({"title": "Endgames"}),
    );
    let study_id = data(&created)["study_id"].as_str().expect("id").to_string();
    let mut add = |fen: &str| {
        call(
            &mut host,
            "add_chapter",
            serde_json::json!({"study_id": study_id, "title": "One", "fen": fen}),
        )
    };
    let start_of = |result: &ToolResult| {
        let board = data(result)["board_id"]
            .as_str()
            .expect("board")
            .to_string();
        db.board(&board).expect("board").expect("row").start_fen
    };

    let endgame = "8/8/8/4k3/8/8/4P3/4K3 w - - 0 1";
    assert_eq!(start_of(&add(endgame)), endgame);
    assert_eq!(start_of(&add("")), START, "an empty fen is no fen");
    let refused = add("not a position");
    assert_eq!(refused.code, result_code::INVALID_ARGUMENTS);
    assert_eq!(db.chapters(&study_id).expect("chapters").len(), 2);
}

#[test]
fn publishing_a_version_that_moved_on_is_a_conflict() {
    let db = rbc_db::Db::open_memory().expect("db");
    let mut host = BoardWriteHost::new(&db, "test");
    let created = call(
        &mut host,
        "create_study",
        serde_json::json!({"title": "Draft"}),
    );
    let study_id = data(&created)["study_id"].as_str().expect("id").to_string();
    let listed = call(&mut host, "list_studies", serde_json::json!({}));
    assert_eq!(data(&listed)[0]["current_version"], serde_json::json!(1));

    let stale = call(
        &mut host,
        "publish_study",
        serde_json::json!({"study_id": study_id, "expected_version": 7}),
    );
    assert_eq!(stale.code, result_code::CONFLICT, "{}", stale.summary);
    let study = db.study(&study_id).expect("study").expect("row");
    assert_eq!(study.lifecycle, "draft", "nothing was published");
}

#[test]
fn a_locked_study_refuses_a_tool_write() {
    // A lock is the manual "do not change this", independent of publishing: the
    // study is still a draft and still refuses.
    let db = rbc_db::Db::open_memory().expect("db");
    let mut host = BoardWriteHost::new(&db, "test");
    let created = call(
        &mut host,
        "create_study",
        serde_json::json!({"title": "Locked", "description": ""}),
    );
    let study_id = data(&created)["study_id"].as_str().expect("id").to_string();
    db.lock_study(&study_id, true).expect("lock");

    let refusal = call(
        &mut host,
        "add_chapter",
        serde_json::json!({"study_id": study_id, "title": "Nope", "fen": START}),
    );
    assert!(!refusal.ok, "a locked study takes no new chapter");
    assert_eq!(refusal.code, result_code::CONFLICT);
    assert!(
        refusal.summary.contains("locked"),
        "the refusal names the rule: {}",
        refusal.summary
    );

    // Unlocking lets the same call through.
    db.lock_study(&study_id, false).expect("unlock");
    let allowed = call(
        &mut host,
        "add_chapter",
        serde_json::json!({"study_id": study_id, "title": "Now yes", "fen": START}),
    );
    assert!(allowed.ok, "{}", allowed.summary);
}
