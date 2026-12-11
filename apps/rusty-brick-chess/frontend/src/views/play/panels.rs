//! The panel beside the board during a game and after it.

use leptos::prelude::*;
use rbc_wire::{MatchState, MatchView, Player, Side};

use super::controller::{Play, Then};
use super::seats::*;
use crate::ai_api::MatchAction;
use crate::board::Board;
use crate::i18n;

/// The scoresheet: numbered rows, each move a button that shows its position.
fn scoresheet(play: Play, payload: &MatchView) -> impl IntoView + use<> {
    let moves: Vec<String> = payload.moves.iter().map(|mv| mv.san.clone()).collect();
    let total = moves.len();
    let language = play.language;
    let cell = move |ply: usize, san: Option<String>| match san {
        Some(san) => view! {
            <button type="button" data-match-ply=ply
                class=move || {
                    let shown = play.replay_ply.get().unwrap_or(total);
                    let pointed = play.coach_ply.get().is_some_and(|(p, _)| p == ply);
                    match (shown == ply, pointed) {
                        (true, _) => "ply cur",
                        (false, true) => "ply pointed",
                        _ => "ply",
                    }
                }
                aria-pressed=move || (play.replay_ply.get().unwrap_or(total) == ply).to_string()
                on:click=move |_| play.replay_ply.set(if ply == total { None } else { Some(ply) })>
                {san}
            </button>
        }
        .into_any(),
        None => view! { <span></span> }.into_any(),
    };
    let rows: Vec<(usize, Option<String>, Option<String>)> = moves
        .chunks(2)
        .enumerate()
        .map(|(row, pair)| (row, pair.first().cloned(), pair.get(1).cloned()))
        .collect();
    view! {
        <div class="match-moves scoresheet">
            {rows.into_iter().map(|(row, white, black)| view! {
                <span class="move-no">{format!("{}.", row + 1)}</span>
                {cell(row * 2 + 1, white)}
                {cell(row * 2 + 2, black)}
            }).collect_view()}
            {(total == 0).then(|| view! {
                <span class="hint scoresheet-empty">{move || i18n::t(&language.get(), "play.no_moves")}</span>
            })}
        </div>
        {move || play.replay_ply.get().map(|ply| view! {
            <p class="replay-note" role="status">
                {move || i18n::tf(&language.get(), "play.reviewing_ply", &[("ply", ply.to_string())])}
                " "
                <button type="button" class="btn quiet" on:click=move |_| play.replay_ply.set(None)>
                    {move || i18n::t(&language.get(), "play.return_live")}
                </button>
            </p>
        })}
    }
}

pub(super) fn game_panel(play: Play, payload: MatchView) -> impl IntoView {
    let language = play.language;
    let t = move |key: &'static str| move || i18n::t(&language.get(), key);
    let lang = language.get_untracked();
    let turn = payload.turn;
    let local = is_local(&payload);
    let person = |seat: &Player| matches!(seat, Player::Human { .. });
    let watching = !person(&payload.white) && !person(&payload.black);
    let tournament = payload.tournament;
    let opponent_name = your_color(&payload).map(|you| seat_name(seat_of(&payload, other(you))));
    let has_model = [&payload.white, &payload.black]
        .into_iter()
        .any(|seat| matches!(seat, Player::Model { .. }));
    let machine_turn = machine_route(&payload).is_some() && !watching;
    let title = match (&opponent_name, local) {
        (_, true) => i18n::t(&lang, "play.over_the_board").to_string(),
        (Some(name), _) => i18n::tf(&lang, "play.versus", &[("name", name.clone())]),
        _ => format!(
            "{} vs {}",
            seat_name(&payload.white),
            seat_name(&payload.black)
        ),
    };
    let name = opponent_name.unwrap_or_default();
    let state = match payload.state {
        MatchState::AwaitingWhite => "awaiting white",
        MatchState::AwaitingBlack => "awaiting black",
        MatchState::Finished => "finished",
        MatchState::Paused => "paused",
    };
    let status = move || {
        let lang = language.get();
        let side_turn = || {
            let side = i18n::side(&lang, turn == Side::White);
            i18n::tf(&lang, "play.side_turn", &[("side", side.to_string())])
        };
        if tournament {
            i18n::t(&lang, "play.tournament_step_hint").to_string()
        } else if watching {
            format!("{state} · {}", side_turn())
        } else if local {
            side_turn()
        } else if !machine_turn {
            i18n::t(&lang, "play.your_turn").to_string()
        } else if play.busy.get() {
            i18n::tf(&lang, "play.is_thinking", &[("name", name.clone())])
        } else {
            i18n::tf(&lang, "play.to_move", &[("name", name.clone())])
        }
    };
    let plies = payload.moves.len();
    view! {
        <div class="play-game">
            <h2>{title}</h2>
            <div class="match-status" role="status">{status}</div>
            {move || play.vote.get().map(|vote| {
                let summary = i18n::tf(&language.get(), "play.knightlm_vote", &[
                    ("votes", vote.winning_votes.to_string()),
                    ("legal", vote.legal_samples.to_string()),
                    ("samples", vote.samples.to_string()),
                    ("direct", vote.direct_move),
                ]);
                view! { <p class="hint">{summary}</p> }
            })}
            {scoresheet(play, &payload)}
            <p class="match-error" role="alert">{move || play.message.get()}</p>
            {move || play.offer_bot.get().then(|| view! {
                <button type="button" class="btn playai-use-bot" on:click=move |_| {
                    play.setup.ai.set("bot".into());
                    play.setup.opponent.set(Opponent::Ai);
                    play.new_game();
                    play.start();
                }>{t("playai.use_bot")}</button>
            })}
            <div class="match-actions">
                {(machine_turn && !tournament).then(|| view! {
                    <button type="button" class="btn match-model-move" hidden=move || play.busy.get()
                        on:click=move |_| {
                            let Some(id) = play.id() else { return };
                            play.message.set(String::new());
                            play.tasks.spawn(play.drive(id));
                        }>{t("play.ask_move")}</button>
                })}
                {(!watching && !tournament).then(|| view! {
                    <button type="button" class="btn match-takeback"
                        disabled=move || play.busy.get() || plies == 0
                        on:click=move |_| play.takeback()>{t("play.takeback")}</button>
                })}
                {(local && !tournament).then(|| view! {
                    <button type="button" class="btn match-draw" disabled=move || play.busy.get()
                        on:click=move |_| play.act(MatchAction::Draw)>{t("play.draw")}</button>
                })}
                {(!watching && !tournament).then(|| view! {
                    <button type="button" class="btn match-resign" disabled=move || play.busy.get()
                        on:click=move |_| play.resign()>{t("play.resign")}</button>
                })}
                {(watching && !tournament).then(|| view! {
                    <button type="button" class="btn match-step" disabled=move || play.busy.get()
                        on:click=move |_| play.act(MatchAction::Step(1))>{t("play.step")}</button>
                    <button type="button" class="btn match-step-5" disabled=move || play.busy.get()
                        on:click=move |_| play.act(MatchAction::Step(5))>{t("play.step5")}</button>
                    <button type="button" class="btn match-pause"
                        on:click=move |_| play.act(MatchAction::Pause)>{t("common.pause")}</button>
                    <button type="button" class="btn match-resume"
                        on:click=move |_| play.act(MatchAction::Resume)>{t("play.resume")}</button>
                    <button type="button" class="btn match-reset"
                        on:click=move |_| play.act(MatchAction::Reset)>{t("common.reset")}</button>
                })}
            </div>
            {(has_model && !watching).then(|| chat_box(play))}
            <button type="button" class="btn quiet play-leave" on:click=move |_| play.new_game()>
                {t("play.leave")}
            </button>
        </div>
    }
}

fn chat_box(play: Play) -> impl IntoView {
    let language = play.language;
    let t = move |key: &'static str| move || i18n::t(&language.get(), key);
    view! {
        <div class="match-chat">
            {move || if play.models.chat_on.get() {
                view! {
                    <ul class="chat-log" aria-live="polite">
                        {move || play.chat_log.get().into_iter().map(|(role, text)| view! {
                            <li class=format!("chat-line {role}")>{text}</li>
                        }).collect_view()}
                    </ul>
                    {move || play.coach_ply.get().map(|(ply, fen)| view! {
                        <div class="coach-pointer" role="status">
                            <span>{i18n::tf(&language.get(), "play.coach_pointing", &[("ply", ply.to_string())])}</span>
                            <Board
                                pgn=Signal::derive(String::new)
                                load_fen=Signal::derive(move || Some((fen.clone(), "standard".into())))
                                board_only=true
                                read_only=true
                            />
                        </div>
                    })}
                    <div class="chat-compose">
                        <input class="chat-input" type="text"
                            placeholder=t("play.chat_placeholder")
                            prop:value=move || play.chat_input.get()
                            on:input=move |event| play.chat_input.set(event_target_value(&event))
                            on:keydown=move |event| if event.key() == "Enter" { play.send_chat(); } />
                        <button type="button" class="btn chat-send" disabled=move || play.busy.get()
                            on:click=move |_| play.send_chat()>{t("play.chat_send")}</button>
                    </div>
                }.into_any()
            } else {
                view! { <p class="hint">{t("play.chat_off_note")}</p> }.into_any()
            }}
        </div>
    }
}

pub(super) fn result_panel(play: Play, payload: MatchView) -> impl IntoView {
    let language = play.language;
    let t = move |key: &'static str| move || i18n::t(&language.get(), key);
    let (head, why) = result_keys(&payload).unwrap_or(("play.result_over", "play.game_over"));
    let plies = payload.moves.len();
    // The names the screen shows, as in the Library copy.
    let pgn = named_pgn(&payload);
    let tournament = payload.tournament;
    // A finished game goes to the Library by itself; tournament games are kept
    // by the tournament.
    let seen_live = play.live.get_untracked().is_some()
        && play.live.get_untracked() == play.selected.get_untracked();
    if !tournament && plies > 0 && seen_live && !play.saved.get_untracked() {
        play.save(Then::Stay);
    }
    view! {
        <div class="play-result">
            <p class="result-head" role="status">{t(head)}</p>
            <p class="result-why">
                {move || i18n::tn(&language.get(), plies.div_ceil(2), "play.result_line_1", "play.result_line", &[
                    ("why", i18n::t(&language.get(), why).to_string()),
                ])}
            </p>
            <div class="result-actions">
                {(!tournament).then(|| view! {
                    <button type="button" class="btn primary match-rematch" disabled=move || play.busy.get()
                        on:click=move |_| play.rematch()>{t("play.rematch")}</button>
                })}
                <button type="button" class="btn match-review" on:click=move |_| play.save(Then::Review)>{t("review.open")}</button>
                <button type="button" class="btn match-open" on:click=move |_| play.save(Then::Analyse)>{t("play.analyse")}</button>
                <button type="button" class="btn match-save" disabled=move || play.saved.get()
                    on:click=move |_| play.save(Then::Stay)>
                    {move || i18n::t(&language.get(), if play.saved.get() { "play.saved" } else { "play.save" })}
                </button>
                <button type="button" class="btn match-export"
                    on:click=move |_| crate::model::download("game.pgn", &pgn)>{t("play.export")}</button>
                <button type="button" class="btn quiet match-new" on:click=move |_| play.new_game()>{t("play.new_game")}</button>
            </div>
            <p class="match-error" role="alert">{move || play.message.get()}</p>
            {scoresheet(play, &payload)}
        </div>
    }
}
