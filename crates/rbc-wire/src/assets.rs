//! What a person adds to the app: sounds, piece sets and board pictures.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// `POST /api/sounds/custom/{name}`: the sound as a data URL.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundUpload {
    pub data: String,
}

/// `POST /api/pieces`: a piece set's SVG files by piece code (`wK`, `bN`, ...).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PieceSetUpload {
    pub name: String,
    pub files: BTreeMap<String, String>,
}

/// `POST /api/vision/recognize`: a picture of a board as a data URL.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisionImage {
    pub image: String,
}

/// A piece set a person added (`GET /api/pieces`): its name and how many of
/// the twelve pieces it has.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PieceSet {
    pub name: String,
    pub pieces: usize,
}

/// `GET /api/vision`: whether the board-recognition model is on disk, and
/// what it is.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisionStatus {
    pub installed: bool,
    pub path: String,
    pub bytes: u64,
    pub name: String,
    pub license: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

/// The position read from a picture of a board.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recognition {
    /// The piece placement field of a FEN.
    pub placement: String,
    pub confidence: f32,
    pub board: [f32; 4],
    pub detections: usize,
    pub turn: String,
}
