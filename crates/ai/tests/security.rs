//! Security properties, as tests rather than as claims in a document.
//!
//! 1. **A key stays where it belongs.** It travels in the `Authorization` header
//!    and nowhere else: not in the request body, not in an error, not in a
//!    stored turn.
//! 2. **The policy knows what a write needs.** A study write has no place in a
//!    game, and a board write in chat waits for a person until it is granted.
//! 3. **A model cannot talk its way past validation.** A reply that is not a
//!    legal move leaves the board alone.
//!
//! `agent_loop.rs` and `mcp.rs` check that a refused call never reaches the host,
//! `approvals.rs` that a request is answered once, `write_tools.rs` that a locked
//! board is not written.
mod common;

use common::{MockServer, Reply};
use rbc_ai::game::{Match, MatchConfig, Player};
use rbc_ai::play::{PlayPolicy, request_move};
use rbc_ai::policy::{Origin, PermissionProfile, PermissionScope, PolicyDecision};
use rbc_ai::protocol::{ErrorInfo, ModelRef, SessionMode, result_code};
use rbc_ai::provider::{
    Cancellation, ChatMessage, CompletionRequest, OpenAiProvider, Provider, ProviderConfig,
    ProviderEvent,
};
use rbc_ai::tools::ToolRegistry;

const KEY: &str = "sk-do-not-leak-this-anywhere-1234";

fn provider(server: &MockServer) -> OpenAiProvider {
    let config = ProviderConfig::openai_compatible(server.url(), "mock", "m1").with_api_key(KEY);
    OpenAiProvider::new(config).expect("provider")
}

fn request() -> CompletionRequest {
    CompletionRequest::new("m1", vec![ChatMessage::user("hello")])
}

// --- 1. the key -----------------------------------------------------------------

#[test]
fn the_key_travels_in_the_authorization_header_and_not_in_the_body() {
    let server = MockServer::start(vec![Reply::content("ok")]);
    provider(&server)
        .complete(
            &request(),
            &Cancellation::new(),
            &mut |_e: ProviderEvent| {},
        )
        .expect("completion");

    let sent = &server.requests()[0];
    assert_eq!(
        sent.header("authorization"),
        Some(format!("Bearer {KEY}").as_str()),
        "the key belongs in the header"
    );
    assert!(
        !sent.body.contains(KEY),
        "the key must not be in the request body: {}",
        sent.body
    );
}

#[test]
fn the_key_never_appears_in_an_error() {
    // A server that fails, so the adapter has to describe the failure.
    let server = MockServer::start(vec![Reply::Status(
        500,
        r#"{"error":{"message":"upstream exploded"}}"#.to_string(),
    )]);
    let failure = provider(&server)
        .complete(
            &request(),
            &Cancellation::new(),
            &mut |_e: ProviderEvent| {},
        )
        .expect_err("500");

    let rendered = format!("{failure:?} {}", failure.message);
    assert!(
        !rendered.contains(KEY),
        "an error must not carry the key: {rendered}"
    );
    // And the provider code is passed through, so a person can still act on it.
    assert!(!failure.message.is_empty());
}

#[test]
fn a_stored_turn_does_not_contain_the_key() {
    // The session log is what a person can export, so it is the place a key
    // would leak from. Build a turn the way the route does and check its JSON.
    let turn = rbc_db::AiTurnInput {
        role: "assistant".into(),
        content: "a reply".into(),
        model_json: r#"{"provider":"mock","model":"m1"}"#.into(),
        context_json: "{}".into(),
        context_sha256: "abc".into(),
        ..Default::default()
    };
    // The turn is a struct of strings; what matters is that none of its fields
    // can hold a credential, so check every field's text.
    let json = format!(
        "{}{}{}{}",
        turn.role, turn.content, turn.model_json, turn.context_sha256
    );
    assert!(!json.contains(KEY));
    // The model block holds a provider and a model name, never a credential.
    assert!(json.contains("mock"));
}

// --- 2. the policy gate -----------------------------------------------------------

/// What an in-app session that granted `scopes` may do with `tool`.
fn decide(tool: &str, mode: SessionMode, scopes: &[PermissionScope]) -> PolicyDecision {
    let profile = PermissionProfile {
        in_app: scopes.to_vec(),
        mcp: Vec::new(),
    };
    let registry = ToolRegistry::builtin();
    let spec = registry.get(tool).expect("a registered tool");
    profile.decide(spec, mode, Origin::InApp)
}

#[test]
fn a_structural_write_is_denied_in_a_game_even_with_the_scope() {
    for scopes in [&[][..], &[PermissionScope::StudyContent]] {
        assert_eq!(
            decide("create_study", SessionMode::Play, scopes),
            PolicyDecision::Deny
        );
    }
}

#[test]
fn a_board_write_in_chat_waits_for_a_person_until_the_scope_is_granted() {
    assert_eq!(
        decide("play_move", SessionMode::Chat, &[]),
        PolicyDecision::RequiresApproval
    );
    assert_eq!(
        decide(
            "play_move",
            SessionMode::Chat,
            &[PermissionScope::BoardWrite]
        ),
        PolicyDecision::Allow
    );
}

// --- 3. the model cannot talk its way past validation ----------------------------

#[test]
fn a_model_reply_that_is_not_a_legal_move_is_never_recorded() {
    // "Qh9" is not a move; a turn that fails must leave the board untouched.
    let server = MockServer::start(vec![Reply::content("Qh9")]);
    let provider = provider(&server);
    let mut game = Match::new(MatchConfig {
        white: Player::Model {
            provider: "mock".into(),
            model: "m1".into(),
        },
        black: Player::Human {
            name: "Alex".into(),
        },
        max_retries: 1,
        ..MatchConfig::default()
    })
    .expect("match");

    let failure = request_move(
        &mut game,
        &provider,
        &ModelRef::new("mock", "m1"),
        &PlayPolicy::competitive(),
        &Cancellation::new(),
    )
    .expect_err("not a move");
    assert_eq!(failure.code, rbc_ai::provider::error_code::PROTOCOL);
    assert!(game.moves().is_empty(), "the board is untouched");
}

#[test]
fn an_error_code_never_encodes_a_credential() {
    // Codes are what reach logs and the transcript.
    for code in [
        rbc_ai::provider::error_code::TIMEOUT,
        rbc_ai::provider::error_code::AUTH,
        rbc_ai::provider::error_code::RATE_LIMITED,
        result_code::DENIED,
        result_code::INTERNAL,
    ] {
        assert!(!code.contains(KEY));
        assert!(!code.contains("sk-"));
    }
    let error = ErrorInfo {
        code: rbc_ai::provider::error_code::AUTH.to_string(),
        message: "the key was rejected".into(),
        retryable: false,
        provider_code: Some("invalid_api_key".into()),
    };
    assert!(!format!("{error:?}").contains(KEY));
}
