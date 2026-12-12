//! `.rbcstudy` round-trips: export, parse, write back, and what happens to
//! fields this build has never seen.

use rbc_ai::study_bundle::{self, SCHEMA};
use rbc_db::{Db, Refusal};

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

fn study_with_content(db: &Db) -> String {
    let study = db
        .create_study("Ruy Lopez", "the main lines")
        .expect("study");
    // A chapter comes with a board of its own; that is the one a study usually
    // authors, so the fixture uses it rather than adding a second.
    let (_chapter, board) = db
        .add_chapter(&study.id, "Morphy", START, "## notes")
        .expect("chapter");
    db.update_board_content(
        &board.id,
        1,
        r#"{"moves":["e4","e5","Nf3"],"arrows":[{"from":"e2","to":"e4"}],"circles":[],"notes_md":"a note"}"#,
        Some("test"),
    )
    .expect("content");
    study.id
}

#[test]
fn a_study_exports_as_the_schema_the_design_fixes() {
    let db = Db::open_memory().expect("db");
    let id = study_with_content(&db);
    let bundle = study_bundle::export(&db, &id).expect("export");

    assert_eq!(bundle["schema"], serde_json::json!(SCHEMA));
    assert_eq!(bundle["title"], serde_json::json!("Ruy Lopez"));
    assert_eq!(bundle.get("lua"), Some(&serde_json::Value::Null), "R2");
    let chapters = bundle["chapters"].as_array().expect("chapters");
    assert_eq!(chapters.len(), 1);
    assert_eq!(chapters[0]["title"], serde_json::json!("Morphy"));
    assert_eq!(chapters[0]["notes_md"], serde_json::json!("## notes"));
    let boards = chapters[0]["boards"].as_array().expect("boards");
    assert_eq!(boards.len(), 1);
    assert_eq!(boards[0]["fen"], serde_json::json!(START));
    assert_eq!(boards[0]["notes_md"], serde_json::json!("a note"));
    let pgn = boards[0]["pgn"].as_str().expect("pgn");
    assert!(pgn.contains("1. e4 e5 2. Nf3"), "{pgn}");
    assert!(pgn.contains("[Round \"Morphy\"]"), "{pgn}");
}

/// A duplicated chapter shows the boards of the original one and owns none.
#[test]
fn a_duplicated_chapter_exports_with_its_boards() {
    let db = Db::open_memory().expect("db");
    let id = study_with_content(&db);
    let original = db.chapters(&id).expect("chapters").remove(0);
    db.duplicate_chapter(&id, &original.id).expect("duplicate");

    let bundle = study_bundle::export(&db, &id).expect("export");
    let chapters = bundle["chapters"].as_array().expect("chapters");
    assert_eq!(chapters.len(), 2);
    let (first, copy) = (&chapters[0]["boards"], &chapters[1]["boards"]);
    assert_eq!(copy.as_array().expect("boards").len(), 1);
    // The PGN names the chapter, so only that differs.
    assert_eq!(copy[0]["id"], first[0]["id"]);
    assert_eq!(copy[0]["arrows"], first[0]["arrows"]);
}

#[test]
fn export_then_parse_then_write_is_lossless_for_what_we_know() {
    let db = Db::open_memory().expect("db");
    let id = study_with_content(&db);
    let exported = study_bundle::export(&db, &id).expect("export");
    let parsed = study_bundle::parse(&exported).expect("parse");

    assert_eq!(parsed.title, "Ruy Lopez");
    assert_eq!(parsed.chapters.len(), 1);
    assert_eq!(parsed.chapters[0].boards.len(), 1);
    assert_eq!(study_bundle::to_json(&parsed), exported);
}

#[test]
fn a_missing_study_is_refused_as_not_found() {
    let db = Db::open_memory().expect("db");
    let error = study_bundle::export(&db, "gone").expect_err("refused");
    assert_eq!(
        error.downcast_ref(),
        Some(&Refusal::NotFound("study gone not found".into()))
    );
}

#[test]
fn a_header_survives_any_title() {
    let db = Db::open_memory().expect("db");
    let study = db.create_study("Study", "").expect("study").id;
    db.add_chapter(&study, "The \"main\" line\n\n1. h4", START, "")
        .expect("chapter");
    let bundle = study_bundle::export(&db, &study).expect("export");
    let pgn = bundle["chapters"][0]["boards"][0]["pgn"]
        .as_str()
        .expect("pgn");
    assert!(
        pgn.contains("[Round \"The \\\"main\\\" line  1. h4\"]\n"),
        "{pgn}"
    );
    assert!(pgn.ends_with("\n\n*\n"), "{pgn}");
}

#[test]
fn a_field_from_a_newer_build_survives_a_round_trip() {
    // An old build that dropped unknown fields would corrupt a newer bundle by
    // editing it; keeping them is the whole point of `other`.
    let db = Db::open_memory().expect("db");
    let id = study_with_content(&db);
    let mut bundle = study_bundle::export(&db, &id).expect("export");
    bundle["future_field"] = serde_json::json!({"kept": true});
    bundle["chapters"][0]["future_chapter_field"] = serde_json::json!(7);
    bundle["chapters"][0]["boards"][0]["future_board_field"] = serde_json::json!(["a"]);

    let parsed = study_bundle::parse(&bundle).expect("parse");
    assert_eq!(
        parsed.other["future_field"],
        serde_json::json!({"kept": true})
    );
    assert_eq!(
        parsed.chapters[0].other["future_chapter_field"],
        serde_json::json!(7)
    );
    assert_eq!(
        parsed.chapters[0].boards[0].content["future_board_field"],
        serde_json::json!(["a"])
    );

    let written = study_bundle::to_json(&parsed);
    assert_eq!(written["future_field"], serde_json::json!({"kept": true}));
    assert_eq!(
        written["chapters"][0]["future_chapter_field"],
        serde_json::json!(7)
    );
    assert_eq!(
        written["chapters"][0]["boards"][0]["future_board_field"],
        serde_json::json!(["a"])
    );
}

#[test]
fn something_that_is_not_a_bundle_is_refused() {
    let not_a_bundle = serde_json::json!({"hello": "world"});
    let failure = study_bundle::parse(&not_a_bundle).expect_err("no schema");
    assert!(format!("{failure}").contains("schema"), "{failure}");

    let wrong = serde_json::json!({"schema": "rbc-tournament/1"});
    let failure = study_bundle::parse(&wrong).expect_err("wrong kind");
    assert!(
        format!("{failure}").contains("not a study bundle"),
        "{failure}"
    );
}

#[test]
fn lineage_travels_in_the_bundle() {
    let db = Db::open_memory().expect("db");
    let id = study_with_content(&db);
    db.publish_study(&id, 1).expect("publish");
    let branch = db.branch_study_from_version(&id, 2).expect("branch");

    let bundle = study_bundle::export(&db, &branch.id).expect("export");
    let parsed = study_bundle::parse(&bundle).expect("parse");
    let lineage = parsed.lineage.expect("lineage");
    assert_eq!(lineage.from, id);
    assert_eq!(lineage.version, 2);
}

/// A bundle without its ids: what must come back the same after an import.
fn without_ids(mut bundle: serde_json::Value) -> serde_json::Value {
    bundle.as_object_mut().unwrap().remove("id");
    for chapter in bundle["chapters"].as_array_mut().unwrap() {
        let primary = chapter["primary_board_id"].clone();
        let boards = chapter["boards"].as_array_mut().unwrap();
        let index = boards.iter().position(|board| board["id"] == primary);
        for board in boards.iter_mut() {
            board.as_object_mut().unwrap().remove("id");
        }
        let chapter = chapter.as_object_mut().unwrap();
        chapter.remove("id");
        chapter.insert("primary_board_id".into(), serde_json::json!(index));
    }
    bundle
}

#[test]
fn an_imported_bundle_creates_a_study_that_can_be_exported_again() {
    // The other half of a format: a bundle from another installation becomes a
    // study here, and survives the trip back out.
    let source = Db::open_memory().expect("source");
    let id = study_with_content(&source);
    let chapter = source.chapters(&id).expect("chapters").remove(0);
    let line = source
        .add_board_to_chapter(&id, &chapter.id, "Steinitz line", START, "{}")
        .expect("board");
    source
        .update_board_content(
            &line.id,
            1,
            r#"{"moves":["e4","d6"],"annotations":[{"ply":1,"nag":"?!","comment":"passive"}],
               "ply_shapes":{"2":[{"kind":"arrow","from":"d2","to":"d4","color":"red"}]},
               "metadata":{"source":"book"},"later_field":[1]}"#,
            Some("test"),
        )
        .expect("content");
    source
        .set_chapter_primary_board(&id, &chapter.id, &line.id)
        .expect("primary");
    source
        .update_study(&id, None, None, Some(&["open".into(), "e4".into()]))
        .expect("tags");
    let bundle = study_bundle::export(&source, &id).expect("export");

    let target = Db::open_memory().expect("target");
    let imported = study_bundle::import(&target, &bundle).expect("import");
    assert_eq!((imported.chapters, imported.boards), (1, 2));
    assert!(imported.unknown_fields.is_empty());
    let again = study_bundle::export(&target, &imported.study_id).expect("re-export");
    assert_eq!(without_ids(again), without_ids(bundle));
}

#[test]
fn a_bundle_from_an_older_build_imports_without_a_blank_board() {
    // Older builds wrote moves, arrows and notes only, and titled each board
    // through its PGN's Event.
    let old = serde_json::json!({
        "schema": "rbc-study/1",
        "title": "Old",
        "description_md": "",
        "tags": [],
        "lineage": null,
        "chapters": [{
            "id": "c1", "ordinal": 1, "title": "Morphy", "primary_board_id": "b1",
            "notes_md": "## notes",
            "boards": [{
                "id": "b1",
                "pgn": "[Event \"Main\"]\n[Round \"Morphy\"]\n[Result \"*\"]\n\n1. e4 e5 2. Nf3 *\n",
                "fen": START,
                "arrows": [{"from": "e2", "to": "e4"}],
                "circles": [],
                "notes_md": "a note",
            }],
        }],
        "lua": null,
    });
    let db = Db::open_memory().expect("db");
    let imported = study_bundle::import(&db, &old).expect("import");
    let chapter = db.chapters(&imported.study_id).expect("chapters").remove(0);
    let boards = db.chapter_boards(&chapter).expect("boards");
    assert_eq!(boards.len(), 1, "no empty board beside the bundle's own");
    assert_eq!(chapter.primary_board_id, boards[0].id);
    assert_eq!(boards[0].title, "Main");
    let content: serde_json::Value =
        serde_json::from_str(&boards[0].content_json).expect("content");
    assert_eq!(
        content,
        serde_json::json!({
            "moves": ["e4", "e5", "Nf3"],
            "arrows": [{"from": "e2", "to": "e4"}],
            "circles": [],
            "notes_md": "a note",
        })
    );
}

#[test]
fn a_bundle_whose_moves_cannot_be_played_stores_nothing() {
    let db = Db::open_memory().expect("db");
    let id = study_with_content(&db);
    let mut bundle = study_bundle::export(&db, &id).expect("export");
    bundle["chapters"][0]["boards"][0]["pgn"] = serde_json::json!("1. e4 e5 2. Ke3 *");
    let before = db.studies().expect("studies").len();
    let error = study_bundle::import(&db, &bundle).expect_err("refused");
    assert_eq!(
        error.downcast_ref(),
        Some(&Refusal::Invalid(
            "chapter Morphy, board 1: move 3 (Ke3) is not legal".into()
        ))
    );
    assert_eq!(db.studies().expect("studies").len(), before);
}
