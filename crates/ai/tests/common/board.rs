//! A repository with one board in it, and calls to make on it.
#![allow(dead_code)] // each test file uses its own part of this

use rbc_ai::protocol::ToolCall;
use rbc_db::{Board, Db};

pub const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// An in-memory database holding one workspace with one board that holds `content`.
pub fn setup(content: &str) -> (Db, Board) {
    let db = Db::open_memory().expect("in-memory database");
    let workspace = db
        .create_workspace("Analysis", "analysis")
        .expect("workspace");
    let board = db
        .create_board(
            "workspace",
            &workspace.id,
            "analysis",
            "Board 1",
            START,
            content,
        )
        .expect("board");
    (db, board)
}

pub fn call(name: &str, arguments: serde_json::Value) -> ToolCall {
    ToolCall::new("call_1", name, arguments)
}

/// "Play `text`" on `board` at the revision it was read at.
pub fn move_call(board: &Board, text: &str) -> ToolCall {
    call(
        "play_move",
        serde_json::json!({
            "board_id": board.id,
            "move": text,
            "expected_revision": board.revision,
        }),
    )
}
