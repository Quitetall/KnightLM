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
