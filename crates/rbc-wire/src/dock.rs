//! The Analysis dock's answer: what the assistant said, and what it drew or
//! played on the person's own board.

use serde::{Deserialize, Serialize};

/// One arrow drawn on the board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Arrow {
    pub from: String,
    pub to: String,
    #[serde(default = "default_color")]
    pub color: String,
}

/// One highlighted square.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Circle {
    pub square: String,
    #[serde(default = "default_color")]
    pub color: String,
}

/// The colour of an arrow or circle that names none.
pub const DEFAULT_COLOR: &str = "green";

fn default_color() -> String {
    DEFAULT_COLOR.to_string()
}

/// A change for the client to make on the person's board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ClientAction {
    Arrow(Arrow),
    Circle(Circle),
    /// Remove every arrow and circle the assistant drew.
    Clear,
    /// Play this move from the position the turn was about.
    Move {
        uci: String,
        san: String,
    },
}

/// What one dock turn said and did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DockReply {
    pub reply: String,
    /// In the order the model asked for them.
    pub actions: Vec<ClientAction>,
    /// Every tool the model called, refused calls too.
    pub tools: Vec<String>,
}

/// `POST /api/chat`: a message to the dock, about this position.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockChat {
    pub message: String,
    #[serde(default)]
    pub fen: Option<String>,
    #[serde(default)]
    pub depth: Option<u32>,
}
