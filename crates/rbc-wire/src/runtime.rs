//! The managed KnightLM runtime: what `/api/knightlm/runtime` and its install,
//! start and stop answer.

use serde::{Deserialize, Serialize};

/// The runtime's state and what the Play screen needs to explain it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeStatus {
    pub phase: Phase,
    pub mode: RuntimeMode,
    /// Whether the model's files are on this computer.
    pub installed: bool,
    pub download_bytes: u64,
    /// What a private Python would add (0 when one is already usable).
    pub python_download_bytes: u64,
    /// Whether this computer has a pinned Python to download at all.
    pub python_downloadable: bool,
    pub python: PythonInfo,
    /// Where the model runs, in words.
    pub device_note: String,
    /// The base files come from a local folder instead of a download (dev only).
    pub dev_source: bool,
    pub base: BaseModel,
    /// The provider row a seat names to play the model, once it is registered.
    pub provider_id: Option<String>,
}

/// Whether the runtime serves the model or the test stand-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeMode {
    Real,
    /// A stand-in server that plays the first legal move: no weights, no torch.
    Fake,
}

/// The model the adapter is trained on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaseModel {
    pub repo: String,
    pub revision: String,
    pub license: String,
}

/// The Python the model is served with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PythonInfo {
    pub found: bool,
    pub path: Option<String>,
    /// Whether the serving dependencies import (torch etc., or fastapi in fake mode).
    pub ready: bool,
    pub cuda: bool,
}

/// What the runtime is doing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Phase {
    NotInstalled,
    Downloading {
        bytes: u64,
        total: u64,
        file: String,
    },
    Verifying,
    SettingUp {
        step: String,
    },
    Ready,
    Starting,
    Running {
        url: String,
    },
    Error {
        code: Code,
        message: String,
    },
}

/// Why a step failed, as the status reports it (`phase.code`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    Busy,
    NotInstalled,
    StartCancelled,
    PythonMissing,
    PythonSetupFailed,
    DownloadFailed,
    HashMismatch,
    AdapterInvalid,
    ModelCodeMissing,
    ServerExited,
    StartTimeout,
    /// An install that failed with no code of its own.
    InstallFailed,
    /// A start that failed with no code of its own.
    StartFailed,
}
