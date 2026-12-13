//! Stable tool specifications, the built-in registry and argument validation.
//!
//! Tool names, versions and JSON schemas are shared verbatim by the in-app
//! assistant and MCP. The registry deliberately contains chess and study tools
//! only: no Lua execution, no app lifecycle/settings, and no AI chat-session
//! tools. Those boundaries are part of the MCP security model.
//!
//! Validation here is intentionally small and dependency-free: it enforces
//! exactly the JSON Schema keywords the registry lets a schema use, so nothing a
//! schema promises goes unchecked. The host adapters still enforce domain rules
//! such as revision conflicts.

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::protocol::SessionMode;

/// Version stamped on every built-in tool schema.
pub const TOOL_SCHEMA_VERSION: &str = "1.0.0";

/// What a tool can do, used by the permission policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolEffect {
    /// Reads state and never mutates it.
    Read,
    /// Mutates board content: moves, shapes, annotations, notes, board creation.
    BoardWrite,
    /// Mutates session-owned structure: studies, chapters, study prose.
    SessionWrite,
    /// Irreversible operations. Never auto-approved by a board or study grant.
    Destructive,
    /// Queries an external source (engine, opening explorer, tablebase, database).
    External,
    /// Changes only the board in the person's own client, which applies it: an
    /// arrow, a circle, a move on an analysis line. The server stores nothing.
    ClientBoard,
}

/// One versioned tool contract.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    /// Stable snake_case name, for example `play_move`.
    pub name: String,
    /// Schema version. Built-ins all use [`TOOL_SCHEMA_VERSION`].
    pub version: String,
    /// One sentence for the model and the tool card.
    pub description: String,
    /// JSON Schema (object) describing the arguments.
    pub parameters: Value,
    pub effects: ToolEffect,
    /// Interaction modes in which an in-app session may call this tool.
    /// MCP is not mode-gated.
    pub modes: Vec<SessionMode>,
}

impl ToolSpec {
    /// Check the spec's internal consistency. This does not validate a call's
    /// arguments.
    fn validate(&self) -> Result<(), RegistryError> {
        if !valid_tool_name(&self.name) {
            return Err(self.invalid("name must be lowercase snake_case"));
        }
        if self.description.trim().is_empty() {
            return Err(self.invalid("description must not be empty"));
        }

        let schema = self
            .parameters
            .as_object()
            .ok_or_else(|| self.invalid("parameters must be an object schema"))?;
        if schema.get("type").and_then(Value::as_str) != Some("object") {
            return Err(self.invalid("parameters.type must be \"object\""));
        }
        if schema.get("additionalProperties").and_then(Value::as_bool) != Some(false) {
            return Err(self.invalid("parameters.additionalProperties must be false"));
        }

        let properties = schema
            .get("properties")
            .and_then(Value::as_object)
            .ok_or_else(|| self.invalid("parameters.properties must be an object"))?;
        let required = schema
            .get("required")
            .and_then(Value::as_array)
            .ok_or_else(|| self.invalid("parameters.required must be an array"))?;

        let mut required_names = HashSet::new();
        for value in required {
            let Some(name) = value.as_str() else {
                return Err(self.invalid("parameters.required entries must be strings"));
            };
            if !properties.contains_key(name) {
                return Err(self.invalid("required argument is absent from properties"));
            }
            required_names.insert(name);
        }

        // Revisioned writes must never silently default to "latest revision".
        if properties.contains_key("expected_revision")
            && !required_names.contains("expected_revision")
        {
            return Err(self.invalid("expected_revision must be a required argument"));
        }

        for (name, property) in properties {
            self.validate_property(property)?;
            if name == "expected_revision"
                && property.get("type").and_then(Value::as_str) != Some("integer")
            {
                return Err(self.invalid("expected_revision must be an integer"));
            }
        }

        if self.modes.is_empty() {
            return Err(self.invalid("modes must not be empty"));
        }
        let mut modes = HashSet::new();
        for mode in &self.modes {
            if !modes.insert(*mode) {
                return Err(self.invalid("modes must not contain duplicates"));
            }
        }

        Ok(())
    }

    fn validate_property(&self, schema: &Value) -> Result<(), RegistryError> {
        let keywords = schema
            .as_object()
            .ok_or_else(|| self.invalid("each property must be an object schema"))?;
        if !keywords.get("type").is_some_and(valid_schema_type) {
            return Err(self.invalid("each property must declare a JSON type or type array"));
        }
        if !keywords
            .keys()
            .all(|keyword| ENFORCED_KEYWORDS.contains(&keyword.as_str()))
        {
            return Err(self.invalid("a property uses a schema keyword that is not enforced"));
        }
        match keywords.get("items") {
            Some(items) => self.validate_property(items),
            None => Ok(()),
        }
    }

    /// Whether an argument is required by the schema.
    pub fn requires_argument(&self, argument: &str) -> bool {
        self.parameters
            .get("required")
            .and_then(Value::as_array)
            .is_some_and(|required| {
                required
                    .iter()
                    .any(|value| value.as_str() == Some(argument))
            })
    }

    fn invalid(&self, reason: &str) -> RegistryError {
        RegistryError::InvalidTool {
            tool: self.name.clone(),
            reason: reason.to_string(),
        }
    }
}

/// Why a registry could not be constructed or validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    DuplicateTool(String),
    SchemaVersion {
        tool: String,
        expected: String,
        found: String,
    },
    InvalidTool {
        tool: String,
        reason: String,
    },
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateTool(name) => write!(f, "duplicate tool {name:?}"),
            Self::SchemaVersion {
                tool,
                expected,
                found,
            } => write!(
                f,
                "tool {tool:?} uses schema version {found:?}, expected {expected:?}"
            ),
            Self::InvalidTool { tool, reason } => {
                write!(f, "invalid tool {tool:?}: {reason}")
            }
        }
    }
}

impl std::error::Error for RegistryError {}

/// Why an argument object was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgumentError {
    /// Arguments must be a JSON object.
    NotObject,
    /// A key is not declared by the tool's schema.
    UnknownArgument(String),
    /// A required key is absent or null.
    MissingRequired(String),
    /// A value does not match its declared primitive type.
    WrongType { argument: String, expected: String },
    /// A text, number or list is outside the schema's bounds.
    OutOfBounds { argument: String, bound: String },
    /// A value is not one of the schema's allowed enum values.
    InvalidEnum {
        argument: String,
        allowed: Vec<String>,
    },
    /// The tool spec itself is malformed (a programming error).
    InvalidSchema(String),
}

impl fmt::Display for ArgumentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotObject => f.write_str("arguments must be a JSON object"),
            Self::UnknownArgument(name) => write!(f, "unknown argument {name:?}"),
            Self::MissingRequired(name) => write!(f, "missing required argument {name:?}"),
            Self::WrongType { argument, expected } => {
                write!(f, "argument {argument:?} must be of type {expected}")
            }
            Self::OutOfBounds { argument, bound } => {
                write!(f, "argument {argument:?} must be {bound}")
            }
            Self::InvalidEnum { argument, allowed } => write!(
                f,
                "argument {argument:?} must be one of [{}]",
                allowed.join(", ")
            ),
            Self::InvalidSchema(reason) => write!(f, "invalid tool schema: {reason}"),
        }
    }
}

impl std::error::Error for ArgumentError {}

/// Why a named call was refused before execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// No such tool is registered.
    UnknownTool(String),
    /// The tool exists but the arguments are invalid.
    InvalidArguments(ArgumentError),
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownTool(name) => write!(f, "unknown tool {name:?}"),
            Self::InvalidArguments(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for CallError {}

impl From<ArgumentError> for CallError {
    fn from(error: ArgumentError) -> Self {
        Self::InvalidArguments(error)
    }
}

/// An ordered catalog of tool specs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolRegistry {
    tools: Vec<ToolSpec>,
}

impl ToolRegistry {
    /// Build a registry, rejecting duplicates, mismatched versions and malformed
    /// specs.
    pub fn new(tools: Vec<ToolSpec>) -> Result<Self, RegistryError> {
        let registry = Self { tools };
        registry.validate()?;
        Ok(registry)
    }

    /// The registry shared by the assistant and MCP.
    pub fn builtin() -> Self {
        let registry = Self {
            tools: builtin_specs(),
        };
        registry
            .validate()
            .expect("built-in tool registry must be valid");
        registry
    }

    /// The Analysis dock's tools, over the position on the person's own board
    /// rather than a stored one; see [`crate::analysis_dock`].
    pub fn analysis_dock() -> Self {
        Self::new(analysis_dock_specs()).expect("analysis dock registry must be valid")
    }

    /// Validate every spec and enforce registry-wide invariants.
    pub fn validate(&self) -> Result<(), RegistryError> {
        let mut names = HashSet::new();
        for spec in &self.tools {
            if !names.insert(spec.name.as_str()) {
                return Err(RegistryError::DuplicateTool(spec.name.clone()));
            }
            if spec.version != TOOL_SCHEMA_VERSION {
                return Err(RegistryError::SchemaVersion {
                    tool: spec.name.clone(),
                    expected: TOOL_SCHEMA_VERSION.to_string(),
                    found: spec.version.clone(),
                });
            }
            spec.validate()?;
        }
        Ok(())
    }

    /// Look up a tool by name.
    pub fn get(&self, name: &str) -> Option<&ToolSpec> {
        self.tools.iter().find(|spec| spec.name == name)
    }

    /// All tool names in registration order.
    pub fn names(&self) -> Vec<&str> {
        self.tools.iter().map(|spec| spec.name.as_str()).collect()
    }

    /// Iterate over specs in registration order.
    pub fn iter(&self) -> impl Iterator<Item = &ToolSpec> {
        self.tools.iter()
    }

    pub fn len(&self) -> usize {
        self.tools.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }

    /// Resolve a tool and validate its arguments with [`validate_arguments`].
    pub fn validate_call(&self, name: &str, arguments: &Value) -> Result<&ToolSpec, CallError> {
        let spec = self
            .get(name)
            .ok_or_else(|| CallError::UnknownTool(name.to_string()))?;
        validate_arguments(spec, arguments)?;
        Ok(spec)
    }
}

/// Validate arguments against the small, supported subset of JSON Schema.
///
/// Refuses: non-object arguments, unknown keys, missing/null required keys, and
/// any value that breaks a keyword its schema uses. Nested object
/// properties are type-checked as objects but not descended into, because the
/// built-in schemas are flat.
pub fn validate_arguments(spec: &ToolSpec, arguments: &Value) -> Result<(), ArgumentError> {
    let object = arguments.as_object().ok_or(ArgumentError::NotObject)?;
    let schema = spec
        .parameters
        .as_object()
        .ok_or_else(|| ArgumentError::InvalidSchema("parameters must be an object".into()))?;
    let properties = schema
        .get("properties")
        .and_then(Value::as_object)
        .ok_or_else(|| ArgumentError::InvalidSchema("properties must be an object".into()))?;
    let required = schema
        .get("required")
        .and_then(Value::as_array)
        .ok_or_else(|| ArgumentError::InvalidSchema("required must be an array".into()))?;

    for key in object.keys() {
        if !properties.contains_key(key) {
            return Err(ArgumentError::UnknownArgument(key.clone()));
        }
    }

    for name in required {
        let name = name
            .as_str()
            .ok_or_else(|| ArgumentError::InvalidSchema("required entry is not a string".into()))?;
        if object.get(name).is_none_or(Value::is_null) {
            return Err(ArgumentError::MissingRequired(name.to_string()));
        }
    }

    for (key, property) in properties {
        // An optional null is treated as absent.
        if let Some(value) = object.get(key).filter(|value| !value.is_null()) {
            validate_value(key, value, property)?;
        }
    }

    Ok(())
}

/// The schema keywords [`validate_value`] enforces. A spec may use no other.
const ENFORCED_KEYWORDS: [&str; 9] = [
    "type",
    "enum",
    "minLength",
    "maxLength",
    "minimum",
    "maximum",
    "minItems",
    "maxItems",
    "items",
];

fn validate_value(name: &str, value: &Value, schema: &Value) -> Result<(), ArgumentError> {
    if let Some(kind) = schema.get("type")
        && !matches_schema_type(kind, value)
    {
        return Err(ArgumentError::WrongType {
            argument: name.to_string(),
            expected: type_label(kind),
        });
    }

    if let Some(allowed) = schema.get("enum").and_then(Value::as_array)
        && !allowed.iter().any(|candidate| candidate == value)
    {
        return Err(ArgumentError::InvalidEnum {
            argument: name.to_string(),
            allowed: allowed
                .iter()
                .map(|candidate| match candidate {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                })
                .collect(),
        });
    }

    // What the bounds measure: characters, the number itself, or items.
    let (size, least, most, unit) = match value {
        Value::String(text) => (
            text.chars().count() as f64,
            "minLength",
            "maxLength",
            " character(s)",
        ),
        Value::Number(number) => (
            number.as_f64().unwrap_or(f64::NAN),
            "minimum",
            "maximum",
            "",
        ),
        Value::Array(items) => (items.len() as f64, "minItems", "maxItems", " item(s)"),
        _ => return Ok(()),
    };
    let bound = |keyword: &str| schema.get(keyword).and_then(Value::as_f64);
    let broken = match (bound(least), bound(most)) {
        (Some(least), _) if size < least => Some(format!("at least {least}{unit}")),
        (_, Some(most)) if size > most => Some(format!("at most {most}{unit}")),
        _ => None,
    };
    if let Some(bound) = broken {
        return Err(ArgumentError::OutOfBounds {
            argument: name.to_string(),
            bound,
        });
    }

    if let (Value::Array(items), Some(schema)) = (value, schema.get("items")) {
        for (index, item) in items.iter().enumerate() {
            validate_value(&format!("{name}[{index}]"), item, schema)?;
        }
    }
    Ok(())
}

fn matches_schema_type(kind: &Value, value: &Value) -> bool {
    match kind {
        Value::String(kind) => matches_type(kind, value),
        Value::Array(kinds) => kinds
            .iter()
            .filter_map(Value::as_str)
            .any(|kind| matches_type(kind, value)),
        _ => true,
    }
}

fn matches_type(kind: &str, value: &Value) -> bool {
    match kind {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        _ => true,
    }
}

fn type_label(kind: &Value) -> String {
    match kind {
        Value::String(kind) => kind.clone(),
        Value::Array(kinds) => kinds
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("|"),
        _ => "value".to_string(),
    }
}

fn valid_schema_type(kind: &Value) -> bool {
    match kind {
        Value::String(kind) => is_json_type(kind),
        Value::Array(kinds) => {
            !kinds.is_empty() && kinds.iter().filter_map(Value::as_str).all(is_json_type)
        }
        _ => false,
    }
}

fn is_json_type(kind: &str) -> bool {
    matches!(
        kind,
        "object" | "array" | "string" | "number" | "integer" | "boolean" | "null"
    )
}

fn valid_tool_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(first) if first.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

// --- Built-in specs -------------------------------------------------------

const ALL_MODES: &[SessionMode] = &[SessionMode::Chat, SessionMode::Play, SessionMode::Watch];
const CHAT_ONLY: &[SessionMode] = &[SessionMode::Chat];

fn spec(
    name: &str,
    description: &str,
    parameters: Value,
    effects: ToolEffect,
    modes: &[SessionMode],
) -> ToolSpec {
    ToolSpec {
        name: name.to_string(),
        version: TOOL_SCHEMA_VERSION.to_string(),
        description: description.to_string(),
        parameters,
        effects,
        modes: modes.to_vec(),
    }
}

fn read(name: &str, description: &str, parameters: Value) -> ToolSpec {
    spec(name, description, parameters, ToolEffect::Read, ALL_MODES)
}

fn external(name: &str, description: &str, parameters: Value) -> ToolSpec {
    spec(
        name,
        description,
        parameters,
        ToolEffect::External,
        ALL_MODES,
    )
}

fn board_write(
    name: &str,
    description: &str,
    parameters: Value,
    modes: &[SessionMode],
) -> ToolSpec {
    spec(name, description, parameters, ToolEffect::BoardWrite, modes)
}

fn session_write(name: &str, description: &str, parameters: Value) -> ToolSpec {
    spec(
        name,
        description,
        parameters,
        ToolEffect::SessionWrite,
        CHAT_ONLY,
    )
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

fn id_prop() -> Value {
    json!({"type": "string", "minLength": 1})
}

fn optional_id_prop() -> Value {
    json!({"type": "string"})
}

fn string_prop() -> Value {
    json!({"type": "string"})
}

fn revision_prop() -> Value {
    json!({"type": "integer", "minimum": 0})
}

fn version_prop() -> Value {
    json!({"type": "integer", "minimum": 1})
}

fn color_prop() -> Value {
    json!({"type": "string", "enum": ["green", "red", "blue", "yellow"]})
}

fn board_kind_prop() -> Value {
    json!({
        "type": "string",
        "enum": [
            "analysis",
            "game",
            "puzzle",
            "study_primary",
            "study_additional",
            "compare"
        ]
    })
}

fn opening_source_prop() -> Value {
    json!({"type": "string", "enum": ["local", "lichess", "masters"]})
}

fn builtin_specs() -> Vec<ToolSpec> {
    vec![
        // --- Read ---------------------------------------------------------
        read(
            "get_position",
            "Read the current position, FEN, turn and revision of a board.",
            object(
                json!({
                    "board_id": id_prop()
                }),
                &["board_id"],
            ),
        ),
        read(
            "get_history",
            "Read the moves played on a board, as SAN with the FEN after each.",
            object(
                json!({
                    "board_id": id_prop()
                }),
                &["board_id"],
            ),
        ),
        read(
            "legal_moves",
            "List legal moves for the current position, sorted SAN and UCI.",
            object(
                json!({
                    "board_id": id_prop()
                }),
                &["board_id"],
            ),
        ),
        external(
            "analyze",
            "Run the engine on a board and return lines, score, PV and fingerprint.",
            object(
                json!({
                    "board_id": id_prop(),
                    "depth": {"type": "integer", "minimum": 1}
                }),
                &["board_id"],
            ),
        ),
        external(
            "evaluate",
            "Return the current evaluation summary for a board.",
            object(
                json!({
                    "board_id": id_prop()
                }),
                &["board_id"],
            ),
        ),
        external(
            "opening_explorer",
            "Look up opening moves from the local, Lichess or masters source.",
            object(
                json!({
                    "board_id": id_prop(),
                    "source": opening_source_prop(),
                    "fen": string_prop()
                }),
                &["board_id"],
            ),
        ),
        external(
            "search_database",
            "Search the game database and return aggregate counts and samples.",
            object(
                json!({
                    "query": {"type": "string", "minLength": 1}
                }),
                &["query"],
            ),
        ),
        external(
            "get_game",
            "Read one game from the database by the game_id search_database returns: its tags, SAN main line and PGN.",
            object(
                json!({
                    "game_id": {"type": "string", "minLength": 1}
                }),
                &["game_id"],
            ),
        ),
        external(
            "tablebase",
            "Query tablebase win/draw/loss and distance-to-zero for a board.",
            object(
                json!({
                    "board_id": id_prop()
                }),
                &["board_id"],
            ),
        ),
        read(
            "list_workspaces",
            "List workspaces with ids, kinds and board counts.",
            object(json!({}), &[]),
        ),
        read(
            "list_boards",
            "List boards 50 at a time, optionally scoped to one workspace; offset skips that many.",
            object(
                json!({
                    "workspace_id": optional_id_prop(),
                    "offset": {"type": "integer", "minimum": 0}
                }),
                &[],
            ),
        ),
        read(
            "get_board",
            "Read a board's FEN, turn, moves, annotations, arrows, circles and notes.",
            object(
                json!({
                    "board_id": id_prop()
                }),
                &["board_id"],
            ),
        ),
        read(
            "list_studies",
            "List studies with ids, titles and current versions, 50 at a time; offset skips that many.",
            object(json!({"offset": {"type": "integer", "minimum": 0}}), &[]),
        ),
        read(
            "get_study",
            "Read a study's chapters, boards and metadata.",
            object(
                json!({
                    "study_id": id_prop()
                }),
                &["study_id"],
            ),
        ),
        read(
            "get_chapter",
            "Read one chapter, its primary board and its notes.",
            object(
                json!({
                    "study_id": id_prop(),
                    "chapter_id": id_prop()
                }),
                &["study_id", "chapter_id"],
            ),
        ),
        // --- Board writes -------------------------------------------------
        board_write(
            "play_move",
            "Play one legal move on a board. Returns applied, illegal or conflict.",
            object(
                json!({
                    "board_id": id_prop(),
                    "move": {"type": "string", "minLength": 1},
                    "expected_revision": revision_prop()
                }),
                &["board_id", "move", "expected_revision"],
            ),
            ALL_MODES,
        ),
        board_write(
            "draw_arrow",
            "Draw an arrow on a board.",
            object(
                json!({
                    "board_id": id_prop(),
                    "from": {"type": "string", "minLength": 1},
                    "to": {"type": "string", "minLength": 1},
                    "color": color_prop(),
                    "expected_revision": revision_prop()
                }),
                &["board_id", "from", "to", "expected_revision"],
            ),
            ALL_MODES,
        ),
        board_write(
            "draw_circle",
            "Draw a circle on a board square.",
            object(
                json!({
                    "board_id": id_prop(),
                    "square": {"type": "string", "minLength": 1},
                    "color": color_prop(),
                    "expected_revision": revision_prop()
                }),
                &["board_id", "square", "expected_revision"],
            ),
            ALL_MODES,
        ),
        board_write(
            "clear_shapes",
            "Remove all arrows and circles from a board.",
            object(
                json!({
                    "board_id": id_prop(),
                    "expected_revision": revision_prop()
                }),
                &["board_id", "expected_revision"],
            ),
            ALL_MODES,
        ),
        board_write(
            "annotate",
            "Add or replace the annotation on a move. ply is the move's 0-based index: 0 is the first move.",
            object(
                json!({
                    "board_id": id_prop(),
                    "ply": {"type": "integer", "minimum": 0},
                    "nag": {"type": "string"},
                    "comment": {"type": "string"},
                    "expected_revision": revision_prop()
                }),
                &["board_id", "ply", "expected_revision"],
            ),
            ALL_MODES,
        ),
        board_write(
            "write_note",
            "Replace a board's markdown notes.",
            object(
                json!({
                    "board_id": id_prop(),
                    "markdown": {"type": "string"},
                    "expected_revision": revision_prop()
                }),
                &["board_id", "markdown", "expected_revision"],
            ),
            ALL_MODES,
        ),
        board_write(
            "create_board",
            "Create a new board in a workspace.",
            object(
                json!({
                    "workspace_id": id_prop(),
                    "fen": {"type": "string"},
                    "title": {"type": "string"},
                    "kind": board_kind_prop()
                }),
                &["workspace_id"],
            ),
            CHAT_ONLY,
        ),
        board_write(
            "copy_board",
            "Copy a board, creating a new id with provenance.",
            object(
                json!({
                    "board_id": id_prop(),
                    "workspace_id": optional_id_prop(),
                    "title": {"type": "string"}
                }),
                &["board_id"],
            ),
            CHAT_ONLY,
        ),
        // --- Study writes -------------------------------------------------
        // The one tool an MCP client needs to poll an approval. Read-only.
        read(
            "approval_status",
            "Read the state of a queued approval: pending, approved, denied or expired.",
            object(
                json!({
                    "approval_id": {"type": "string", "minLength": 1}
                }),
                &["approval_id"],
            ),
        ),
        session_write(
            "create_study",
            "Create a new study in draft state.",
            object(
                json!({
                    "title": {"type": "string", "minLength": 1},
                    "description": {"type": "string"}
                }),
                &["title"],
            ),
        ),
        session_write(
            "add_chapter",
            "Append a chapter to a study.",
            object(
                json!({
                    "study_id": id_prop(),
                    "title": {"type": "string", "minLength": 1},
                    "fen": {"type": "string"}
                }),
                &["study_id", "title"],
            ),
        ),
        session_write(
            "add_board_to_chapter",
            "Add a board to an existing chapter.",
            object(
                json!({
                    "study_id": id_prop(),
                    "chapter_id": id_prop(),
                    "fen": {"type": "string"},
                    "title": {"type": "string"}
                }),
                &["study_id", "chapter_id"],
            ),
        ),
        session_write(
            "reorder_chapters",
            "Set the chapter order of a study.",
            object(
                json!({
                    "study_id": id_prop(),
                    "chapter_ids": {
                        "type": "array",
                        "items": {"type": "string"},
                        "minItems": 1
                    }
                }),
                &["study_id", "chapter_ids"],
            ),
        ),
        session_write(
            "write_study_text",
            "Replace a study's description or a chapter's markdown notes.",
            object(
                json!({
                    "study_id": id_prop(),
                    "chapter_id": optional_id_prop(),
                    "markdown": {"type": "string"}
                }),
                &["study_id", "markdown"],
            ),
        ),
        session_write(
            "publish_study",
            "Publish the current study draft as a frozen version.",
            object(
                json!({
                    "study_id": id_prop(),
                    "expected_version": version_prop()
                }),
                &["study_id", "expected_version"],
            ),
        ),
    ]
}

fn client_board(name: &str, description: &str, parameters: Value) -> ToolSpec {
    spec(
        name,
        description,
        parameters,
        ToolEffect::ClientBoard,
        ALL_MODES,
    )
}

/// The dock works on the position the client sent, so no tool names a board,
/// and its drawing and moves are the client's to apply.
fn analysis_dock_specs() -> Vec<ToolSpec> {
    vec![
        read(
            "get_position",
            "The position on the board: FEN, side to move and piece count.",
            object(json!({}), &[]),
        ),
        read(
            "legal_moves",
            "Every legal move in the current position, as SAN and UCI.",
            object(json!({}), &[]),
        ),
        external(
            "analyze",
            "Run the engine on the current position and return the best move, score and line.",
            object(
                json!({
                    "depth": {"type": "integer", "minimum": 1, "maximum": 30}
                }),
                &[],
            ),
        ),
        client_board(
            "draw_arrow",
            "Draw an arrow on the board from one square to another, e.g. e2 to e4, to point something out.",
            object(
                json!({
                    "from": square_prop(),
                    "to": square_prop(),
                    "color": color_prop()
                }),
                &["from", "to"],
            ),
        ),
        client_board(
            "draw_circle",
            "Circle a square on the board.",
            object(
                json!({
                    "square": square_prop(),
                    "color": color_prop()
                }),
                &["square"],
            ),
        ),
        client_board(
            "clear_shapes",
            "Remove every arrow and circle from the board.",
            object(json!({}), &[]),
        ),
        client_board(
            "play_move",
            "Play a legal move on the board, as SAN or UCI, e.g. Nf3 or g1f3.",
            object(
                json!({
                    "move": {"type": "string", "minLength": 1}
                }),
                &["move"],
            ),
        ),
    ]
}

// --- Model-facing mode tools (play and coach) ---------------------------------
//
// The KnightLM model sees one of two small tool schemas, never both at once and
// never the app registry above. The schemas are defined here once; the checked-in
// `crates/contract/schemas/model_tools.json` is generated from them (a test pins the
// two together) and `model/prompt.py` reads that file. Contract:
// `docs/model/modes-and-tools.md`.

/// Which mode the model is in. Chat off is [`ModelMode::Play`] (competition);
/// chat on is [`ModelMode::Coach`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModelMode {
    Play,
    Coach,
}

impl ModelMode {
    pub const ALL: [ModelMode; 2] = [ModelMode::Play, ModelMode::Coach];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Play => "play",
            Self::Coach => "coach",
        }
    }

    const fn session_mode(self) -> SessionMode {
        match self {
            Self::Play => SessionMode::Play,
            Self::Coach => SessionMode::Chat,
        }
    }
}

/// Opening and closing markers of a tool call in model output.
pub const TOOL_CALL_OPEN: &str = "<tool_call>";
pub const TOOL_CALL_CLOSE: &str = "</tool_call>";

/// The checked-in JSON form of the model tool schemas, read by Python.
pub use knightlm_contract::MODEL_TOOLS_JSON;

fn square_prop() -> Value {
    json!({"type": "string", "minLength": 2, "maxLength": 2})
}

fn uci_prop() -> Value {
    json!({"type": "string", "minLength": 4, "maxLength": 5})
}

fn uci_list_prop(max: u64) -> Value {
    json!({
        "type": "array",
        "items": {"type": "string"},
        "minItems": 1,
        "maxItems": max
    })
}

fn model_spec(
    mode: ModelMode,
    effects: ToolEffect,
    name: &str,
    description: &str,
    parameters: Value,
) -> ToolSpec {
    spec(
        name,
        description,
        parameters,
        effects,
        &[mode.session_mode()],
    )
}

/// The tool specs one mode may see, in a fixed order.
///
/// Play: `submit_move` plus rules-only queries on the packet position. Coach:
/// scratch-board, marks and game-pointer tools, with no real-move submission.
/// Neither set can reach an engine, a database or the app registry.
pub fn model_tool_specs(mode: ModelMode) -> Vec<ToolSpec> {
    use ToolEffect::{BoardWrite, ClientBoard, Read};
    match mode {
        ModelMode::Play => vec![
            model_spec(
                mode,
                BoardWrite,
                "submit_move",
                "Submit your move for the position in the packet, as UCI, after a short reasoning field written before it. Ends the turn when legal.",
                object(
                    json!({
                        "reasoning": {"type": "string", "maxLength": 400},
                        "move": uci_prop()
                    }),
                    &["move"],
                ),
            ),
            model_spec(
                mode,
                Read,
                "list_legal_moves",
                "List every legal move in the packet position, as UCI.",
                object(json!({}), &[]),
            ),
            model_spec(
                mode,
                Read,
                "what_if",
                "Play up to eight UCI moves on a scratch copy of the packet position; returns the resulting FEN, check state and legal-move count.",
                object(json!({"moves": uci_list_prop(8)}), &["moves"]),
            ),
            model_spec(
                mode,
                Read,
                "attackers_of",
                "List the squares of pieces that attack a square in the packet position.",
                object(json!({"square": square_prop()}), &["square"]),
            ),
            model_spec(
                mode,
                Read,
                "defenders_of",
                "List the squares of pieces that defend the piece on a square in the packet position.",
                object(json!({"square": square_prop()}), &["square"]),
            ),
            model_spec(
                mode,
                Read,
                "gives_check",
                "Say whether a legal UCI move gives check in the packet position.",
                object(json!({"move": uci_prop()}), &["move"]),
            ),
        ],
        ModelMode::Coach => vec![
            model_spec(
                mode,
                Read,
                "scratch_set",
                "Set the scratch board to a FEN. The real game is not changed.",
                object(json!({"fen": {"type": "string", "minLength": 1}}), &["fen"]),
            ),
            model_spec(
                mode,
                Read,
                "scratch_step",
                "Play up to eight UCI moves on the scratch board.",
                object(json!({"moves": uci_list_prop(8)}), &["moves"]),
            ),
            model_spec(
                mode,
                Read,
                "show_game_move",
                "Point at a ply of the game on the board, by ply number.",
                object(json!({"ply": {"type": "integer", "minimum": 0}}), &["ply"]),
            ),
            model_spec(
                mode,
                ClientBoard,
                "mark_arrow",
                "Draw an arrow between two squares.",
                object(
                    json!({"from": square_prop(), "to": square_prop(), "color": color_prop()}),
                    &["from", "to"],
                ),
            ),
            model_spec(
                mode,
                ClientBoard,
                "mark_square",
                "Highlight one square.",
                object(
                    json!({"square": square_prop(), "color": color_prop()}),
                    &["square"],
                ),
            ),
            model_spec(
                mode,
                ClientBoard,
                "clear_marks",
                "Remove every arrow and highlight the model drew.",
                object(json!({}), &[]),
            ),
        ],
    }
}

/// The wire JSON of the model tool schemas: `{schema_version, modes: {mode: [tool]}}`
/// where each tool is `{name, description, parameters}`.
pub fn model_tools_json() -> Value {
    let mut modes = serde_json::Map::new();
    for mode in ModelMode::ALL {
        let tools: Vec<Value> = model_tool_specs(mode)
            .into_iter()
            .map(|t| json!({"name": t.name, "description": t.description, "parameters": t.parameters}))
            .collect();
        modes.insert(mode.as_str().to_string(), Value::Array(tools));
    }
    json!({"schema_version": TOOL_SCHEMA_VERSION, "modes": modes})
}

/// A parsed `<tool_call>` block.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelCall {
    pub name: String,
    pub arguments: Value,
}

/// Why model output did not yield an acceptable tool call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelCallError {
    /// No `<tool_call>` block, an unclosed one, or more than one.
    NotOneCall,
    /// The block is not `{"name": string, "arguments": object}` JSON.
    Malformed(String),
    /// The tool is not in the schema this mode sees (including tools of the other
    /// mode and tools that do not exist).
    NotVisible { mode: ModelMode, name: String },
    /// The tool is visible but its arguments break the schema.
    Arguments(ArgumentError),
}

impl fmt::Display for ModelCallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotOneCall => f.write_str("expected exactly one tool call"),
            Self::Malformed(why) => write!(f, "malformed tool call: {why}"),
            Self::NotVisible { mode, name } => {
                write!(
                    f,
                    "tool `{name}` is not available in {} mode",
                    mode.as_str()
                )
            }
            Self::Arguments(err) => write!(f, "bad arguments: {err}"),
        }
    }
}

impl std::error::Error for ModelCallError {}

/// The byte offsets of the opening and the closing marker, when `text` holds
/// exactly one of each in that order. `model/prompt.py` counts them the same way.
pub(crate) fn single_tool_call_span(text: &str) -> Option<(usize, usize)> {
    if text.matches(TOOL_CALL_OPEN).count() != 1 || text.matches(TOOL_CALL_CLOSE).count() != 1 {
        return None;
    }
    let (start, end) = (text.find(TOOL_CALL_OPEN)?, text.find(TOOL_CALL_CLOSE)?);
    (start < end).then_some((start, end))
}

/// Parse exactly one `<tool_call>{"name":..,"arguments":{..}}</tool_call>` block.
/// Text outside the block is ignored; the harness shows none of it.
pub fn parse_model_call(text: &str) -> Result<ModelCall, ModelCallError> {
    let (start, end) = single_tool_call_span(text).ok_or(ModelCallError::NotOneCall)?;
    let value: Value = serde_json::from_str(text[start + TOOL_CALL_OPEN.len()..end].trim())
        .map_err(|err| ModelCallError::Malformed(err.to_string()))?;
    let object = value
        .as_object()
        .ok_or_else(|| ModelCallError::Malformed("not an object".into()))?;
    if let Some(key) = object.keys().find(|k| *k != "name" && *k != "arguments") {
        return Err(ModelCallError::Malformed(format!("unknown field `{key}`")));
    }
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| ModelCallError::Malformed("missing string `name`".into()))?
        .to_string();
    let arguments = object
        .get("arguments")
        .cloned()
        .ok_or_else(|| ModelCallError::Malformed("missing `arguments`".into()))?;
    Ok(ModelCall { name, arguments })
}

/// The tools one mode sees, and nothing else.
#[derive(Debug, Clone)]
pub struct ModelToolbox {
    mode: ModelMode,
    registry: ToolRegistry,
}

impl ModelToolbox {
    pub fn new(mode: ModelMode) -> Self {
        let registry =
            ToolRegistry::new(model_tool_specs(mode)).expect("model tool registry must be valid");
        Self { mode, registry }
    }

    /// Accept a call only if the tool is in this mode's schema and the arguments
    /// match it. A tool of the other mode is refused exactly like an unknown one.
    pub fn check_call(&self, call: &ModelCall) -> Result<&ToolSpec, ModelCallError> {
        match self.registry.validate_call(&call.name, &call.arguments) {
            Ok(spec) => Ok(spec),
            Err(CallError::UnknownTool(name)) => Err(ModelCallError::NotVisible {
                mode: self.mode,
                name,
            }),
            Err(CallError::InvalidArguments(err)) => Err(ModelCallError::Arguments(err)),
        }
    }
}

/// What the harness does with one `submit_move` attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmitOutcome {
    /// The move is legal; play it and end the turn.
    Accepted(String),
    /// Illegal: return `error` to the model as the tool result and let it retry.
    Rejected { error: String, attempts_left: u32 },
    /// Attempts are spent: fall back to the existing constrained-decoding path.
    Fallback,
}

/// Bounded error-and-retry for `submit_move`. `max_attempts` counts every
/// submission, like `MatchConfig::max_retries`; at least one is always allowed.
#[derive(Debug, Clone)]
pub struct SubmitMoveGate {
    legal: Vec<String>,
    max_attempts: u32,
    attempts: u32,
}

impl SubmitMoveGate {
    pub fn new(legal: Vec<String>, max_attempts: u32) -> Self {
        Self {
            legal,
            max_attempts: max_attempts.max(1),
            attempts: 0,
        }
    }

    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    /// Count one failed attempt that was not a move: a malformed call, a tool
    /// outside the schema or bad arguments (docs/model/modes-and-tools.md
    /// section 5: each counts as an attempt).
    pub fn reject(&mut self, error: String) -> SubmitOutcome {
        if self.attempts >= self.max_attempts {
            return SubmitOutcome::Fallback;
        }
        self.attempts += 1;
        if self.attempts >= self.max_attempts {
            return SubmitOutcome::Fallback;
        }
        SubmitOutcome::Rejected {
            error,
            attempts_left: self.max_attempts - self.attempts,
        }
    }

    pub fn submit(&mut self, mv: &str) -> SubmitOutcome {
        if self.attempts >= self.max_attempts {
            return SubmitOutcome::Fallback;
        }
        self.attempts += 1;
        if let Some(found) = self.legal.iter().find(|m| m.as_str() == mv) {
            return SubmitOutcome::Accepted(found.clone());
        }
        if self.attempts >= self.max_attempts {
            return SubmitOutcome::Fallback;
        }
        let shown: String = mv.chars().take(8).collect();
        SubmitOutcome::Rejected {
            error: format!(
                "`{shown}` is not a legal move in this position. Call list_legal_moves or submit another UCI move."
            ),
            attempts_left: self.max_attempts - self.attempts,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXPECTED_TOOLS: &[&str] = &[
        "approval_status",
        "get_position",
        "get_history",
        "legal_moves",
        "analyze",
        "evaluate",
        "opening_explorer",
        "search_database",
        "get_game",
        "tablebase",
        "list_workspaces",
        "list_boards",
        "get_board",
        "list_studies",
        "get_study",
        "get_chapter",
        "play_move",
        "draw_arrow",
        "draw_circle",
        "clear_shapes",
        "annotate",
        "write_note",
        "create_board",
        "copy_board",
        "create_study",
        "add_chapter",
        "add_board_to_chapter",
        "reorder_chapters",
        "write_study_text",
        "publish_study",
    ];

    const REVISIONED_WRITES: &[&str] = &[
        "play_move",
        "draw_arrow",
        "draw_circle",
        "clear_shapes",
        "annotate",
        "write_note",
    ];

    fn builtin() -> ToolRegistry {
        ToolRegistry::builtin()
    }

    fn sample_value(property: &Value) -> Value {
        if let Some(first) = property
            .get("enum")
            .and_then(Value::as_array)
            .and_then(|values| values.first())
        {
            return first.clone();
        }
        match property
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("string")
        {
            "integer" => json!(property.get("minimum").and_then(Value::as_u64).unwrap_or(0)),
            "number" => json!(0),
            "boolean" => json!(true),
            "array" => json!(["x"]),
            "object" => json!({}),
            _ => json!("x"),
        }
    }

    fn sample_arguments(spec: &ToolSpec) -> Value {
        let properties = spec.parameters["properties"]
            .as_object()
            .expect("properties");
        let required = spec.parameters["required"].as_array().expect("required");
        let mut arguments = serde_json::Map::new();
        for name in required {
            let name = name.as_str().expect("required name");
            let property = properties.get(name).expect("required property");
            arguments.insert(name.to_string(), sample_value(property));
        }
        Value::Object(arguments)
    }

    #[test]
    fn registry_contains_expected_tools() {
        let registry = builtin();
        let mut names = registry.names();
        names.sort_unstable();
        let mut expected = EXPECTED_TOOLS.to_vec();
        expected.sort_unstable();
        assert_eq!(names, expected);
        assert_eq!(registry.len(), EXPECTED_TOOLS.len());
        registry.validate().expect("built-in registry is valid");
    }

    #[test]
    fn registry_contains_no_lua_app_or_chat_tools() {
        let registry = builtin();
        for name in registry.names() {
            let tokens: Vec<&str> = name.split('_').collect();
            assert!(!tokens.contains(&"lua"), "unexpected Lua tool {name}");
            assert!(!tokens.contains(&"chat"), "unexpected chat tool {name}");
            assert!(
                !tokens.contains(&"session"),
                "unexpected session tool {name}"
            );
            assert!(
                !tokens.contains(&"setting") && !tokens.contains(&"settings"),
                "unexpected settings tool {name}"
            );
            assert!(
                !tokens.contains(&"app"),
                "unexpected app-lifecycle tool {name}"
            );
        }
        for forbidden in [
            "run_lua",
            "eval_lua",
            "get_settings",
            "update_settings",
            "list_sessions",
            "create_session",
            "delete_session",
            "get_session",
            "shutdown_app",
        ] {
            assert!(
                registry.get(forbidden).is_none(),
                "{forbidden} must not be registered"
            );
        }
    }

    #[test]
    fn unknown_tool_is_refused() {
        let registry = builtin();
        assert!(registry.get("run_lua").is_none());
        assert_eq!(
            registry.validate_call("run_lua", &json!({})),
            Err(CallError::UnknownTool("run_lua".into()))
        );
    }

    #[test]
    fn unknown_argument_is_refused() {
        let registry = builtin();
        let error = registry
            .validate_call("get_board", &json!({"board_id": "b1", "bogus": 1}))
            .expect_err("unknown argument must fail");
        assert_eq!(
            error,
            CallError::InvalidArguments(ArgumentError::UnknownArgument("bogus".into()))
        );
        // Even tools with no arguments refuse extra keys.
        let error = registry
            .validate_call("list_workspaces", &json!({"workspace_id": "w1"}))
            .expect_err("unknown argument must fail");
        assert_eq!(
            error,
            CallError::InvalidArguments(ArgumentError::UnknownArgument("workspace_id".into()))
        );
    }

    #[test]
    fn required_arguments_are_enforced() {
        let registry = builtin();
        let error = registry
            .validate_call("get_board", &json!({}))
            .expect_err("missing board_id");
        assert_eq!(
            error,
            CallError::InvalidArguments(ArgumentError::MissingRequired("board_id".into()))
        );
    }

    #[test]
    fn argument_types_are_checked() {
        let registry = builtin();
        let play = registry.get("play_move").unwrap();
        let mut arguments = sample_arguments(play);
        arguments["move"] = json!(5);
        assert_eq!(
            validate_arguments(play, &arguments),
            Err(ArgumentError::WrongType {
                argument: "move".into(),
                expected: "string".into(),
            })
        );

        // Wrong enum value.
        let arrow = registry.get("draw_arrow").unwrap();
        let mut arguments = sample_arguments(arrow);
        arguments["color"] = json!("purple");
        assert_eq!(
            validate_arguments(arrow, &arguments),
            Err(ArgumentError::InvalidEnum {
                argument: "color".into(),
                allowed: vec!["green".into(), "red".into(), "blue".into(), "yellow".into()],
            })
        );
    }

    #[test]
    fn schema_bounds_are_enforced() {
        let registry = builtin();
        let check = |tool: &str, arguments: Value| registry.validate_call(tool, &arguments).err();
        let out_of_bounds = |argument: &str, bound: &str| {
            Some(CallError::InvalidArguments(ArgumentError::OutOfBounds {
                argument: argument.into(),
                bound: bound.into(),
            }))
        };

        assert_eq!(check("create_study", json!({"title": "x"})), None);
        assert_eq!(
            check("create_study", json!({"title": ""})),
            out_of_bounds("title", "at least 1 character(s)")
        );
        let clear = |revision: i64| json!({"board_id": "b", "expected_revision": revision});
        assert_eq!(check("clear_shapes", clear(0)), None);
        assert_eq!(
            check("clear_shapes", clear(-1)),
            out_of_bounds("expected_revision", "at least 0")
        );
        let reorder = |ids: Value| json!({"study_id": "s", "chapter_ids": ids});
        assert_eq!(check("reorder_chapters", reorder(json!(["c"]))), None);
        assert_eq!(
            check("reorder_chapters", reorder(json!([]))),
            out_of_bounds("chapter_ids", "at least 1 item(s)")
        );
        assert_eq!(
            check("reorder_chapters", reorder(json!(["c", null]))),
            Some(CallError::InvalidArguments(ArgumentError::WrongType {
                argument: "chapter_ids[1]".into(),
                expected: "string".into(),
            }))
        );

        let play = ModelToolbox::new(ModelMode::Play);
        let submit = |length: usize| {
            play.check_call(&call(
                "submit_move",
                json!({"move": "e2e4", "reasoning": "é".repeat(length)}),
            ))
        };
        assert!(submit(400).is_ok(), "characters are counted, not bytes");
        assert!(matches!(
            submit(401),
            Err(ModelCallError::Arguments(ArgumentError::OutOfBounds { .. }))
        ));
    }

    #[test]
    fn non_object_arguments_are_refused() {
        let registry = builtin();
        let error = registry
            .validate_call("get_board", &json!("board-1"))
            .expect_err("scalar arguments");
        assert_eq!(error, CallError::InvalidArguments(ArgumentError::NotObject));
    }

    #[test]
    fn optional_arguments_may_be_omitted_or_null() {
        let registry = builtin();
        let analyze = registry.get("analyze").unwrap();
        assert!(validate_arguments(analyze, &json!({"board_id": "b1"})).is_ok());
        assert!(validate_arguments(analyze, &json!({"board_id": "b1", "depth": null})).is_ok());
        let chapter = registry.get("get_chapter").unwrap();
        assert!(
            validate_arguments(chapter, &json!({"study_id": "s1", "chapter_id": "c1"})).is_ok()
        );
    }

    #[test]
    fn expected_revision_is_required_on_revisioned_writes() {
        let registry = builtin();
        for name in REVISIONED_WRITES {
            let spec = registry.get(name).unwrap_or_else(|| panic!("{name}"));
            assert!(
                spec.requires_argument("expected_revision"),
                "{name} must require expected_revision"
            );
            let mut arguments = sample_arguments(spec)
                .as_object()
                .expect("sample object")
                .clone();
            arguments.remove("expected_revision");
            assert_eq!(
                validate_arguments(spec, &Value::Object(arguments)),
                Err(ArgumentError::MissingRequired("expected_revision".into())),
                "{name} accepted a write without expected_revision"
            );
        }
        // Publishing is versioned rather than revisioned.
        let publish = registry.get("publish_study").unwrap();
        assert!(publish.requires_argument("expected_version"));
        assert!(!publish.requires_argument("expected_revision"));
    }

    #[test]
    fn every_builtin_accepts_well_typed_arguments() {
        let registry = builtin();
        for spec in registry.iter() {
            let arguments = sample_arguments(spec);
            validate_arguments(spec, &arguments)
                .unwrap_or_else(|error| panic!("{} sample rejected: {error}", spec.name));
        }
    }

    #[test]
    fn duplicate_names_are_refused() {
        let registry = builtin();
        let spec = registry.get("get_board").unwrap().clone();
        assert_eq!(
            ToolRegistry::new(vec![spec.clone(), spec]),
            Err(RegistryError::DuplicateTool("get_board".into()))
        );
    }

    #[test]
    fn schema_version_mismatch_is_refused() {
        let registry = builtin();
        let mut spec = registry.get("get_board").unwrap().clone();
        spec.version = "2.0.0".into();
        assert_eq!(
            ToolRegistry::new(vec![spec]),
            Err(RegistryError::SchemaVersion {
                tool: "get_board".into(),
                expected: TOOL_SCHEMA_VERSION.into(),
                found: "2.0.0".into(),
            })
        );
    }

    #[test]
    fn malformed_specs_are_refused() {
        let registry = builtin();

        let mut open = registry.get("get_board").unwrap().clone();
        open.parameters["additionalProperties"] = json!(true);
        assert!(matches!(
            ToolRegistry::new(vec![open]),
            Err(RegistryError::InvalidTool { .. })
        ));

        let mut optional_revision = registry.get("play_move").unwrap().clone();
        optional_revision.parameters["required"] = json!(["board_id", "move"]);
        assert!(matches!(
            ToolRegistry::new(vec![optional_revision]),
            Err(RegistryError::InvalidTool { .. })
        ));

        let mut unenforced = registry.get("get_board").unwrap().clone();
        unenforced.parameters["properties"]["board_id"]["pattern"] = json!("x");
        assert!(matches!(
            ToolRegistry::new(vec![unenforced]),
            Err(RegistryError::InvalidTool { .. })
        ));

        let mut bad_name = registry.get("get_board").unwrap().clone();
        bad_name.name = "GetBoard".into();
        assert!(matches!(
            ToolRegistry::new(vec![bad_name]),
            Err(RegistryError::InvalidTool { .. })
        ));
    }

    // --- model mode tools ---------------------------------------------------

    fn model_names(mode: ModelMode) -> Vec<String> {
        model_tool_specs(mode).into_iter().map(|t| t.name).collect()
    }

    fn call(name: &str, arguments: Value) -> ModelCall {
        ModelCall {
            name: name.into(),
            arguments,
        }
    }

    #[test]
    fn model_tool_sets_are_disjoint_valid_and_engine_free() {
        let play = model_names(ModelMode::Play);
        let coach = model_names(ModelMode::Coach);
        assert!(play.iter().all(|n| !coach.contains(n)));
        for mode in ModelMode::ALL {
            ToolRegistry::new(model_tool_specs(mode)).unwrap();
            for spec in model_tool_specs(mode) {
                assert!(
                    matches!(
                        spec.effects,
                        ToolEffect::Read | ToolEffect::BoardWrite | ToolEffect::ClientBoard
                    ),
                    "{} must not reach an engine or study state",
                    spec.name
                );
                // The coach's marks are drawn by the client; only a real move lands in the game.
                assert_eq!(
                    spec.effects == ToolEffect::BoardWrite,
                    spec.name == "submit_move",
                    "{}",
                    spec.name
                );
                for banned in ["engine", "analy", "evaluat", "stockfish", "tablebase"] {
                    assert!(!spec.name.contains(banned), "{}", spec.name);
                }
            }
        }
        // Real-move submission exists only in play mode.
        assert!(play.contains(&"submit_move".to_string()));
        assert!(
            !coach
                .iter()
                .any(|n| n.contains("submit") || n.contains("move") && n != "show_game_move")
        );
    }

    #[test]
    fn call_outside_the_visible_schema_is_rejected() {
        let play = ModelToolbox::new(ModelMode::Play);
        let coach = ModelToolbox::new(ModelMode::Coach);
        let cross = call("scratch_set", json!({"fen": "8/8/8/8/8/8/8/8 w - - 0 1"}));
        assert!(matches!(
            play.check_call(&cross),
            Err(ModelCallError::NotVisible {
                mode: ModelMode::Play,
                ..
            })
        ));
        let submit = call("submit_move", json!({"move": "e2e4"}));
        assert!(matches!(
            coach.check_call(&submit),
            Err(ModelCallError::NotVisible {
                mode: ModelMode::Coach,
                ..
            })
        ));
        // App-registry and engine tools do not exist for the model at all.
        for name in ["analyze", "play_move", "evaluate", "get_position"] {
            for toolbox in [&play, &coach] {
                assert!(matches!(
                    toolbox.check_call(&call(name, json!({"board_id": "b"}))),
                    Err(ModelCallError::NotVisible { .. })
                ));
            }
        }
        assert!(
            play.check_call(&call("submit_move", json!({"move": "e2e4"})))
                .is_ok()
        );
        assert!(matches!(
            play.check_call(&call("submit_move", json!({"move": "e2e4", "extra": 1}))),
            Err(ModelCallError::Arguments(_))
        ));
        assert!(matches!(
            play.check_call(&call("submit_move", json!({}))),
            Err(ModelCallError::Arguments(_))
        ));
    }

    #[test]
    fn tool_call_text_parses_exactly_one_block() {
        let ok =
            r#"thinking <tool_call>{"name":"submit_move","arguments":{"move":"g1f3"}}</tool_call>"#;
        let parsed = parse_model_call(ok).unwrap();
        assert_eq!(parsed.name, "submit_move");
        assert_eq!(parsed.arguments, json!({"move": "g1f3"}));
        assert_eq!(parse_model_call("g1f3"), Err(ModelCallError::NotOneCall));
        let two = format!("{ok}{ok}");
        assert_eq!(parse_model_call(&two), Err(ModelCallError::NotOneCall));
        assert!(matches!(
            parse_model_call("<tool_call>{nope</tool_call>"),
            Err(ModelCallError::Malformed(_))
        ));
        assert!(matches!(
            parse_model_call(r#"<tool_call>{"name":"x","arguments":{},"z":1}</tool_call>"#),
            Err(ModelCallError::Malformed(_))
        ));
    }

    #[test]
    fn illegal_submit_move_errors_retries_then_falls_back() {
        let legal = vec!["e2e4".to_string(), "g1f3".to_string()];
        let mut gate = SubmitMoveGate::new(legal.clone(), 3);
        let SubmitOutcome::Rejected {
            error,
            attempts_left,
        } = gate.submit("e2e5")
        else {
            panic!("illegal move must be rejected");
        };
        assert!(error.contains("not a legal move") && error.contains("list_legal_moves"));
        assert_eq!(attempts_left, 2);
        assert!(matches!(
            gate.submit("zzzz"),
            SubmitOutcome::Rejected {
                attempts_left: 1,
                ..
            }
        ));
        // The last attempt is spent: fall back, and stay fallen back.
        assert_eq!(gate.submit("a1a1"), SubmitOutcome::Fallback);
        assert_eq!(gate.submit("e2e4"), SubmitOutcome::Fallback);
        assert_eq!(gate.attempts(), 3);

        // A legal retry within budget is accepted.
        let mut gate = SubmitMoveGate::new(legal.clone(), 3);
        assert!(matches!(
            gate.submit("h2h9"),
            SubmitOutcome::Rejected { .. }
        ));
        assert_eq!(gate.submit("g1f3"), SubmitOutcome::Accepted("g1f3".into()));

        // Zero is clamped to one attempt; an illegal first move falls back at once.
        let mut gate = SubmitMoveGate::new(legal, 0);
        assert_eq!(gate.submit("e2e5"), SubmitOutcome::Fallback);

        // The echoed move is bounded.
        let mut gate = SubmitMoveGate::new(vec!["e2e4".into()], 2);
        let SubmitOutcome::Rejected { error, .. } = gate.submit(&"x".repeat(500)) else {
            panic!()
        };
        assert!(error.len() < 200);
    }

    #[test]
    fn checked_in_model_tools_json_matches_the_rust_schemas() {
        let generated = serde_json::to_string_pretty(&model_tools_json()).unwrap() + "\n";
        if std::env::var_os("UPDATE_MODEL_TOOLS").is_some() {
            let path = format!("{}/model_tools.json", knightlm_contract::schemas_dir());
            std::fs::write(path, &generated).unwrap();
        }
        let on_disk: Value = serde_json::from_str(MODEL_TOOLS_JSON).unwrap();
        assert_eq!(
            on_disk,
            model_tools_json(),
            "regenerate with UPDATE_MODEL_TOOLS=1 cargo test -p rbc-ai model_tools_json"
        );
    }
}
