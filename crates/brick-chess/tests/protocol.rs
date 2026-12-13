use brick_chess::protocol;
use brick_chess::{Command, Event, Widget};

fn play(w: &mut Widget, san: &str) -> Vec<Event> {
    w.apply(Command::Play {
        san: Some(san.into()),
        uci: None,
    })
}

#[test]
fn plays_san_and_updates_fen() {
    let mut w = Widget::new();
    let ev = play(&mut w, "e4");
    assert!(matches!(&ev[0], Event::Move { uci, san, .. } if uci == "e2e4" && san == "e4"));
    assert!(
        w.fen()
            .starts_with("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b")
    );
    play(&mut w, "e5");
    assert!(w.fen().contains("4p3"));
}

#[test]
fn illegal_move_is_an_error_event() {
    let mut w = Widget::new();
    let ev = w.apply(Command::Play {
        san: None,
        uci: Some("e2e5".into()),
    });
    assert!(matches!(&ev[0], Event::Error { code, .. } if code == "illegal_move"));
}

#[test]
fn select_reports_legal_targets() {
    let mut w = Widget::new();
    let ev = w.apply(Command::Select {
        square: "e2".into(),
    });
    match &ev[0] {
        Event::Selected { square, targets } => {
            assert_eq!(square, "e2");
            assert!(targets.contains(&"e3".to_string()));
            assert!(targets.contains(&"e4".to_string()));
        }
        other => panic!("expected Selected, got {other:?}"),
    }
}

#[test]
fn history_goto_and_undo() {
    let mut w = Widget::new();
    play(&mut w, "e4");
    play(&mut w, "e5");
    let fen_after = w.fen();
    w.apply(Command::Goto { index: 0 });
    assert!(
        w.fen()
            .starts_with("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w")
    );
    w.apply(Command::Goto { index: 2 });
    assert_eq!(w.fen(), fen_after);
    w.apply(Command::Undo);
    assert!(w.fen().contains("4P3/8/PPPP1PPP") || w.fen().contains("4P3"));
}

#[test]
fn checkmate_reports_game_over() {
    // Fool's mate: 1. f3 e5 2. g4 Qh4#
    let mut w = Widget::new();
    for san in ["f3", "e5", "g4"] {
        play(&mut w, san);
    }
    let ev = play(&mut w, "Qh4#");
    assert!(
        ev.iter().any(|e| matches!(e, Event::GameOver { result, reason } if result == "0-1" && reason == "checkmate")),
        "expected checkmate game over, got {ev:?}"
    );
    // Any further move is refused explicitly, never silently played.
    let ev = play(&mut w, "e4");
    assert!(
        matches!(&ev[0], Event::Error { .. }),
        "expected refusal, got {ev:?}"
    );
}

#[test]
fn pgn_load_and_export() {
    let mut w = Widget::new();
    let pgn = "1. e4 e5 2. Nf3 Nc6 1-0";
    let ev = w.apply(Command::LoadPgn { pgn: pgn.into() });
    assert!(matches!(&ev[0], Event::Position { .. }));
    let exported = match w
        .apply(Command::Export {
            format: "pgn".into(),
        })
        .pop()
    {
        Some(Event::Exported { data, .. }) => data,
        other => panic!("expected export, got {other:?}"),
    };
    assert!(exported.contains("e4"));
    assert!(exported.contains("Nf3"));
}

#[test]
fn pgn_load_keeps_full_history() {
    let mut w = Widget::new();
    w.apply(Command::LoadPgn {
        pgn: "1. e4 e5 2. Nf3 Nc6".into(),
    });
    // initial position + four plies
    assert_eq!(w.history_len(), 5);
    assert_eq!(w.history_index(), 4);
    // navigation walks back through the loaded game
    w.apply(Command::Goto { index: 0 });
    assert!(w.fen().starts_with("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP"));
    w.apply(Command::Goto { index: 2 });
    assert!(w.fen().contains("4P3"));
}

#[test]
fn json_protocol_round_trip() {
    let mut w = Widget::new();
    let out = protocol::apply_line(&mut w, r#"{"cmd":"play","san":"e4"}"#);
    assert!(out[0].contains("\"event\":\"move\""));
    let out = protocol::apply_line(&mut w, r#"{"cmd":"select","square":"e5"}"#);
    assert!(out[0].contains("\"event\":\"selected\""));
    let out = protocol::apply_line(&mut w, "not json");
    assert!(out[0].contains("bad_json"));
}

#[test]
fn svg_and_ascii_render() {
    let mut w = Widget::new();
    play(&mut w, "e4");
    let svg = w.export("svg").unwrap();
    assert!(svg.starts_with("<svg"));
    assert!(svg.contains("<path")); // pieces are paths, not text glyphs
    let ascii = w.export("ascii").unwrap();
    assert!(ascii.contains("FEN:"));
    assert!(ascii.contains('P'));
}

#[test]
fn pgn_export_names_its_start_and_variant() {
    let mut w = Widget::new();
    let plain = w.to_pgn();
    assert!(!plain.contains("[FEN "), "{plain}");
    assert!(!plain.contains("[Variant "), "{plain}");

    let fen = "4k3/8/8/8/8/8/4P3/4K3 b - - 0 12";
    w.apply(Command::LoadFen { fen: fen.into() });
    play(&mut w, "Kd7");
    play(&mut w, "e4");
    let pgn = w.to_pgn();
    assert!(
        pgn.contains(&format!("[SetUp \"1\"]\n[FEN \"{fen}\"]")),
        "{pgn}"
    );
    assert!(pgn.contains("12... Kd7 13. e4 *"), "{pgn}");

    let mut back = Widget::new();
    back.apply(Command::LoadPgn { pgn });
    assert_eq!(back.fen(), w.fen());
}

#[test]
fn pgn_export_of_a_chess960_line_replays() {
    let start = "bbrqnnkr/pppppppp/8/8/8/8/PPPPPPPP/BBRQNNKR w KQkq - 0 1";
    let mut w = Widget::new();
    w.apply(Command::SetVariant {
        variant: "chess960".into(),
    });
    w.apply(Command::LoadFen { fen: start.into() });
    play(&mut w, "Ng3");
    play(&mut w, "Ng6");
    // The board castles by moving the king onto its rook.
    let castled = w.apply(Command::Play {
        san: None,
        uci: Some("g1h1".into()),
    });
    assert!(
        matches!(&castled[0], Event::Move { san, .. } if san == "O-O"),
        "{castled:?}"
    );
    let pgn = w.to_pgn();
    assert!(pgn.contains("[Variant \"Chess960\"]"), "{pgn}");
    assert!(pgn.contains(&format!("[FEN \"{start}\"]")), "{pgn}");
    let mut back = Widget::new();
    back.apply(Command::LoadPgn { pgn });
    assert_eq!(back.variant(), "chess960");
    assert_eq!(back.fen(), w.fen());
    assert!(w.fen().contains("/BBRQNRK1 b"), "{}", w.fen());
}

#[test]
fn an_annotated_pgn_is_told_from_a_bare_line() {
    use brick_chess::pgn_is_annotated;
    assert!(!pgn_is_annotated("[Result \"*\"]\n\n1. e4 e5 2. Nf3 *"));
    assert!(pgn_is_annotated("1. e4 (1. d4 d5) e5 *"));
    assert!(pgn_is_annotated("1. e4 {The best} e5 *"));
    assert!(pgn_is_annotated("1. e4 $1 e5 *"));
    assert!(!pgn_is_annotated("not a game ((("));
}

#[test]
fn chess960_starts_are_numbered_as_scharnagl_numbers_them() {
    use brick_chess::chess960_start;
    assert_eq!(
        chess960_start(518).as_deref(),
        Some("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1")
    );
    assert!(
        chess960_start(400)
            .unwrap()
            .starts_with("bbrqnnkr/pppppppp/8/8/8/8/PPPPPPPP/BBRQNNKR w ")
    );
    assert!(chess960_start(0).unwrap().starts_with("bbqnnrkr/"));
    assert!(chess960_start(959).unwrap().starts_with("rkrnnqbb/"));
    assert_eq!(chess960_start(960), None);
}
