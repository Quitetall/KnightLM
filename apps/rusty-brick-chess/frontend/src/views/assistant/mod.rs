//! The Assistant tab: session rail, board, transcript + composer.
//!
//! This is the first functional slice of the assistant workspace described in
//! `30-assistant-ux.md`. It talks to the `/api/ai/*` routes and keeps its own
//! view state. From the app it reads the language, the position the analysis
//! tab is showing and the tab's pinned conversation, and it publishes the open
//! session and its target board back for the board strip.
//!
//! Each part is a module with its own state, made once here: the rail, the
//! transcript, the running turn, the context inspector, the approval queue
//! and the composer. What they all read is [`Chat`].

mod approvals;
mod composer;
mod inspector;
mod rail;
mod transcript;
mod turn;

use leptos::prelude::*;
use rbc_wire::{AiSession, AiTurn};

use crate::api;
use crate::board::Board;
use crate::i18n;
use crate::latest::{Latest, Tasks, Ticket};
use crate::model::{START_FEN, line_pgn};
use crate::views::{AnalysisState, AppState, AssistantState};
use approvals::Approvals;
use inspector::Inspector;
use turn::Turn;

/// The conversations, the one on screen and its turns, shared by every part.
#[derive(Clone, Copy)]
struct Chat {
    tasks: Tasks,
    /// Current while this panel exists: a reply that arrives after you left
    /// is stored by the server and shown next time, not applied to a gone view.
    alive: Ticket,
    language: RwSignal<String>,
    sessions: RwSignal<Vec<AiSession>>,
    selected: RwSignal<Option<String>>,
    turns: RwSignal<Vec<AiTurn>>,
    /// The session whose turn is running in this view, if any: one turn at a time.
    in_flight: RwSignal<Option<String>>,
    error: RwSignal<String>,
}

impl Chat {
    /// Whether the conversation on screen is the one whose turn is running.
    fn sending_here(self) -> bool {
        self.in_flight
            .with(|running| running.is_some() && *running == self.selected.get())
    }

    /// The conversation on screen, as last read.
    fn open_session(self) -> Option<AiSession> {
        let id = self.selected.get()?;
        self.sessions
            .with(|list| list.iter().find(|session| session.id == id).cloned())
    }

    /// Show `session` as the server now has it, in place of the row shown.
    fn update_session(self, session: AiSession) {
        self.sessions.update(|list| {
            if let Some(row) = list.iter_mut().find(|row| row.id == session.id) {
                *row = session;
            }
        });
    }
}

fn sha8(sha: &str) -> String {
    sha.chars().take(8).collect()
}

/// Where a stored board starts; one stored without a start is a standard game.
fn start_of(board: &api::Board) -> &str {
    if board.start_fen.trim().is_empty() {
        START_FEN
    } else {
        &board.start_fen
    }
}

/// A stored board's moves, in SAN from its start.
fn moves_of(board: &api::Board) -> Vec<String> {
    serde_json::from_str::<serde_json::Value>(&board.content_json)
        .ok()
        .and_then(|content| serde_json::from_value(content["moves"].clone()).ok())
        .unwrap_or_default()
}

pub fn assistant(ctx: AppState) -> impl IntoView {
    let tasks = Tasks::new();
    let alive = crate::latest::alive();
    let AnalysisState {
        fen, selected_pgn, ..
    } = ctx.analysis;
    let language = ctx.settings.language;
    let chat = Chat {
        tasks,
        alive,
        language,
        sessions: RwSignal::new(Vec::new()),
        selected: RwSignal::new(None),
        turns: RwSignal::new(Vec::new()),
        in_flight: RwSignal::new(None),
        error: RwSignal::new(String::new()),
    };
    let Chat {
        sessions, selected, ..
    } = chat;
    let AssistantState {
        ai_target_board,
        boards_changed,
        assistant_draft,
        ..
    } = ctx.assistant;
    let inspector = Inspector::new(chat, fen, boards_changed);
    let approvals = Approvals::new(chat, ctx.assistant);
    let turn = Turn::new(chat, inspector, approvals, assistant_draft);

    // The board the conversation works on, as stored, read again after a write.
    let target_board = RwSignal::new(None::<api::Board>);
    let target_load = Latest::new();
    Effect::new(move |_| {
        boards_changed.track();
        let ticket = target_load.ticket();
        let Some(id) = ai_target_board.get() else {
            target_board.set(None);
            return;
        };
        tasks.spawn(async move {
            let board = api::get_board(&id).await.ok();
            if ticket.current() {
                target_board.set(board);
            }
        });
    });

    // The board shows the conversation's target board when it has one, else
    // the position the rest of the app is looking at. With no FEN yet (fresh
    // restore straight into Assistant), fall back to the selected analysis PGN
    // and finally the start position.
    let board_pgn = Signal::derive(move || {
        if let Some(board) = target_board.get() {
            return line_pgn(start_of(&board), &moves_of(&board), &board.variant);
        }
        let current = fen.get();
        if !current.trim().is_empty() {
            return line_pgn(&current, &[], "standard");
        }
        let pgn = selected_pgn.get();
        if !pgn.trim().is_empty() {
            return pgn;
        }
        line_pgn(START_FEN, &[], "standard")
    });
    let selected_title = move || {
        let current = selected.get();
        sessions
            .get()
            .into_iter()
            .find(|session| Some(session.id.as_str()) == current.as_deref())
            .map(|session| session.title)
            .unwrap_or_default()
    };

    view! {
        <section
            class="analysis assistant-page"
            style="grid-template-columns:220px minmax(0,1fr) 360px;gap:1rem;height:100%;min-height:0;"
        >
            {rail::rail(chat, ctx)}

            <div
                class="board-pane"
                style="min-width:0;min-height:0;overflow-y:auto;display:flex;flex-direction:column;gap:.6rem;"
            >
                <div class="panel-head">
                    <h2>{move || i18n::t(&language.get(), "assistant.board")}</h2>
                    <span class="muted assistant-target">
                        {move || match target_board.get() {
                            Some(board) => i18n::tf(&language.get(), "assistant.target", &[("title", board.title)]),
                            None => i18n::t(&language.get(), "assistant.no_target").to_owned(),
                        }}
                    </span>
                </div>
                <Board pgn=board_pgn read_only=true />
            </div>

            <aside class="engine-pane" style="min-height:0;overflow:hidden;">
                <div class="panel-head">
                    <h2>{move || i18n::t(&language.get(), "assistant.chat")}</h2>
                    <span class="muted">{move || selected_title()}</span>
                </div>
                {transcript::transcript(chat, turn, inspector)}
                <div style="display:flex;gap:.4rem;align-items:center;">
                    {approvals::toggle(approvals, language)}
                    {inspector::buttons(inspector, chat)}
                </div>
                {approvals::queue(approvals, chat)}
                {inspector::panel(inspector, language)}
                {composer::composer(chat, turn, ctx)}
            </aside>
        </section>
    }
}
