use crate::api;
use crate::board::Board;
use crate::i18n;
use crate::latest::{Latest, Tasks};
use crate::model::*;
use crate::views::AnalysisState;
use crate::views::AppState;
use crate::views::PracticeState;
use crate::views::SettingsState;
use crate::views::number_input::{on_number_commit, on_number_input};
use leptos::prelude::*;

pub fn practice(ctx: AppState) -> impl IntoView {
    let AnalysisState {
        fen,
        selected_game_id,
        ..
    } = ctx.analysis;
    let PracticeState {
        match_black,
        match_depth,
        match_epoch,
        match_moves,
        match_pgn,
        match_play,
        match_result,
        match_running,
        match_start_fen,
        match_status,
        match_white,
        practice_feedback,
        practice_game,
        practice_games,
        practice_goto,
        practice_hits,
        practice_misses,
        practice_mode,
        practice_pgn,
        practice_pick,
        practice_query,
        practice_sans,
        practice_step,
        spar_color,
        spar_player,
        spar_finished,
        spar_fen,
        spar_pgn,
        spar_play,
        spar_status,
        spar_thinking,
        ..
    } = ctx.practice;
    let SettingsState {
        engines,
        keybinds,
        language,
        ..
    } = ctx.settings;
    let tasks = Tasks::new();
    let on_match_play = crate::handlers::on_match_play(ctx);
    let on_practice_move = crate::handlers::on_practice_move(ctx);
    let on_spar_move = crate::handlers::on_spar_move(ctx);
    let pause_match = crate::handlers::pause_match(ctx);
    let reset_match = crate::handlers::reset_match(ctx);
    let start_guess = crate::handlers::start_guess(ctx);
    let start_match = crate::handlers::start_match(ctx);
    let start_spar = crate::handlers::start_spar(ctx);
    // The games to practise on, for what the filter says. Only the newest
    // filter's search applies.
    let search = Latest::new();
    Effect::new(move |_| {
        let filters = api::Filters {
            player: practice_query.get(),
            ..api::Filters::default()
        };
        let ticket = search.ticket();
        tasks.spawn(async move {
            let result = api::list_games(&filters, 0).await;
            if !ticket.current() {
                return;
            }
            match result {
                Ok((list, _)) => practice_games.set(list),
                Err(error) => practice_feedback.set(error),
            }
        });
    });
    // The match board saw the game end: a fifth repetition or the 75-move rule
    // is in its history, which the engine, given only the position, cannot see.
    let on_match_over = move |(result, reason): (String, String)| {
        if !match_running.get_untracked() {
            return;
        }
        // The engine move asked for after the last one is no longer wanted.
        match_epoch.update(|epoch| *epoch = epoch.wrapping_add(1));
        let lang = language.get_untracked();
        let over = match over_key(&reason) {
            Some(key) => i18n::t(&lang, key).to_owned(),
            None => reason.replace('_', " "),
        };
        match_status.set(i18n::tf(
            &lang,
            "status.d25",
            &[("result", result.clone()), ("over", over)],
        ));
        match_result.set(result);
        match_running.set(false);
    };
    let modes = [
        (PracticeMode::Guess, "practice.guess"),
        (PracticeMode::Spar, "practice.spar"),
        (PracticeMode::Engine, "practice.match"),
    ];
    view! {
        <section class="practice">
            <div class="panel practice-controls">
                <div class="row-btns practice-modes" role="tablist" aria-label=move || i18n::t(&language.get(), "nav.practice")>
                    {modes
                        .into_iter()
                        .map(|(mode, label)| view! {
                            <button
                                class=move || if practice_mode.get() == mode { "mode active" } else { "mode" }
                                role="tab"
                                aria-selected=move || if practice_mode.get() == mode { "true" } else { "false" }
                                on:click=move |_| practice_mode.set(mode)
                            >
                                {move || i18n::t(&language.get(), label)}
                            </button>
                        })
                        .collect_view()}
                </div>
                {move || {
                    if practice_mode.get() == PracticeMode::Guess {
                        view! {
                            <div class="practice-row">
                                <input
                                    type="text"
                                    placeholder=move || i18n::t(&language.get(), "practice.filter")
                                    prop:value=move || practice_query.get()
                                    on:input=move |ev| practice_query.set(event_target_value(&ev))
                                />
                                <select
                                    prop:value=move || practice_pick.get().to_string()
                                    on:change=move |ev| {
                                        practice_pick
                                            .set(event_target_value(&ev).parse().unwrap_or(0))
                                    }
                                >
                                    <option value="0">{move || i18n::t(&language.get(), "practice.choose_game")}</option>
                                    {move || {
                                        practice_games
                                            .get()
                                            .into_iter()
                                            .map(|g| {
                                                let players = i18n::tf(
                                                    &language.get(),
                                                    "db.vs",
                                                    &[("white", g.white), ("black", g.black)],
                                                );
                                                view! {
                                                    <option value=g.id.to_string()>
                                                        {format!("{players} · {}", g.result)}
                                                    </option>
                                                }
                                            })
                                            .collect_view()
                                    }}
                                </select>
                                <button on:click=move |_| start_guess(practice_pick.get_untracked())>
                                    {move || i18n::t(&language.get(), "practice.practise")}
                                </button>
                                <button
                                    disabled=move || selected_game_id.get().is_none()
                                    on:click=move |_| {
                                        if let Some(id) = selected_game_id.get_untracked() {
                                            start_guess(id);
                                        }
                                    }
                                >
                                    {move || i18n::t(&language.get(), "practice.use_analysis")}
                                </button>
                            </div>
                        }
                            .into_any()
                    } else if practice_mode.get() == PracticeMode::Spar {
                        view! {
                            <div class="practice-row">
                                <input
                                    type="text"
                                    placeholder=move || i18n::t(&language.get(), "practice.start_fen_long")
                                    prop:value=move || spar_fen.get()
                                    on:input=move |ev| spar_fen.set(event_target_value(&ev))
                                />
                                <select
                                    prop:value=move || spar_color.get()
                                    on:change=move |ev| spar_color.set(event_target_value(&ev))
                                >
                                    <option value="white">{move || i18n::t(&language.get(), "practice.play_white")}</option>
                                    <option value="black">{move || i18n::t(&language.get(), "practice.play_black")}</option>
                                </select>
                                <button on:click=start_spar>{move || i18n::t(&language.get(), "common.start")}</button>
                            </div>
                        }
                            .into_any()
                    } else {
                        view! {
                            <div class="practice-row">
                                <select
                                    prop:value=move || match_white.get().to_string()
                                    on:change=move |ev| {
                                        match_white.set(event_target_value(&ev).parse().unwrap_or(0))
                                    }
                                >
                                    {move || {
                                        engines
                                            .get()
                                            .into_iter()
                                            .enumerate()
                                            .map(|(i, engine)| {
                                                view! {
                                                    <option value=i.to_string()>
                                                        {i18n::tf(&language.get(), "practice.white_engine", &[("name", engine.name)])}
                                                    </option>
                                                }
                                            })
                                            .collect_view()
                                    }}
                                </select>
                                <select
                                    prop:value=move || match_black.get().to_string()
                                    on:change=move |ev| {
                                        match_black.set(event_target_value(&ev).parse().unwrap_or(0))
                                    }
                                >
                                    {move || {
                                        engines
                                            .get()
                                            .into_iter()
                                            .enumerate()
                                            .map(|(i, engine)| {
                                                view! {
                                                    <option value=i.to_string()>
                                                        {i18n::tf(&language.get(), "practice.black_engine", &[("name", engine.name)])}
                                                    </option>
                                                }
                                            })
                                            .collect_view()
                                    }}
                                </select>
                                <input
                                    type="number"
                                    min="1"
                                    max="30"
                                    title=move || i18n::t(&language.get(), "settings.depth_label")
                                    style="max-width:6rem"
                                    prop:value=move || match_depth.get().to_string()
                                    on:input=on_number_input(match_depth)
                                    on:change=on_number_commit(match_depth, 1, 30)
                                />
                                <input
                                    type="text"
                                    placeholder=move || i18n::t(&language.get(), "practice.start_fen")
                                    prop:value=move || match_start_fen.get()
                                    on:input=move |ev| match_start_fen.set(event_target_value(&ev))
                                />
                                <button on:click=start_match>{move || i18n::t(&language.get(), "common.start")}</button>
                                <button on:click=pause_match>{move || i18n::t(&language.get(), "common.pause")}</button>
                                <button on:click=reset_match>{move || i18n::t(&language.get(), "common.reset")}</button>
                            </div>
                        }
                            .into_any()
                    }
                }}
            </div>

            <div class="analysis practice-board">
                <div class="board-pane">
                    {move || {
                        if practice_mode.get() == PracticeMode::Guess {
                            let side = practice_game
                                .get()
                                .map(|g| i18n::tf(&language.get(), "db.vs", &[("white", g.white), ("black", g.black)]))
                                .unwrap_or_else(|| i18n::t(&language.get(), "practice.guess").into());
                            view! {
                                <Board
                                    pgn=practice_pgn
                                    title=Signal::derive(move || side.clone())
                                    on_move=Callback::new(on_practice_move)
                                    on_position=Callback::new(move |f: String| fen.set(f))
                                    goto=Signal::derive(move || practice_goto.get())
                                    keybinds=Signal::derive(move || keybinds.get())
                                />
                            }
                                .into_any()
                        } else if practice_mode.get() == PracticeMode::Spar {
                            view! {
                                <Board
                                    pgn=spar_pgn
                                    title=Signal::derive(move || i18n::t(&language.get(), "practice.spar").to_string())
                                    orientation=Signal::derive(move || spar_player.get())
                                    play=Signal::derive(move || spar_play.get())
                                    interaction_disabled=Signal::derive(move || {
                                        let black = !white_to_move(&fen.get());
                                        spar_pgn.with(String::is_empty) || spar_thinking.get()
                                            || spar_finished.get() || black != (spar_player.get() == "black")
                                    })
                                    on_move=Callback::new(on_spar_move)
                                    on_position=Callback::new(move |f: String| fen.set(f))
                                    on_play=Callback::new(on_spar_move)
                                    keybinds=Signal::derive(move || keybinds.get())
                                />
                            }
                                .into_any()
                        } else {
                            view! {
                                <Board
                                    pgn=match_pgn
                                    title=Signal::derive(move || i18n::t(&language.get(), "practice.match").to_string())
                                    play=Signal::derive(move || match_play.get())
                                    on_play=Callback::new(on_match_play)
                                    on_game_over=Callback::new(on_match_over)
                                    on_position=Callback::new(move |f: String| fen.set(f))
                                    read_only=true
                                    keybinds=Signal::derive(move || keybinds.get())
                                />
                            }
                                .into_any()
                        }
                    }}
                </div>
                <aside class="engine-pane">
                    <div class="panel-head"><h2>{move || i18n::t(&language.get(), "nav.practice")}</h2></div>
                    {move || {
                        if practice_mode.get() == PracticeMode::Guess {
                            let total = practice_sans.get().len();
                            let step = practice_step.get();
                            let lang = language.get();
                            view! {
                                <div class="engine-body">
                                    <div class="practice-stats">
                                        {i18n::tf(&lang, "practice.move_of", &[
                                            ("n", (step + 1).min(total).to_string()),
                                            ("total", total.to_string()),
                                        ])}
                                    </div>
                                    <div class="muted">
                                        {i18n::tf(&lang, "practice.tally", &[
                                            ("hits", practice_hits.get().to_string()),
                                            ("misses", practice_misses.get().to_string()),
                                        ])}
                                    </div>
                                    <div class="best">{move || practice_feedback.get()}</div>
                                    <div class="row-btns">
                                        <button
                                            disabled=move || practice_sans.get().is_empty()
                                            on:click=move |_| {
                                                if let Some(game) = practice_game.get_untracked() {
                                                    crate::handlers::reset_guess(ctx, &game);
                                                    practice_feedback.set(String::new());
                                                }
                                            }
                                        >
                                            {move || i18n::t(&language.get(), "practice.restart")}
                                        </button>
                                        <button on:click=move |_| {
                                            if let Some(next) = practice_sans
                                                .get_untracked()
                                                .get(practice_step.get_untracked())
                                            {
                                                practice_feedback.set(i18n::tf(
                                                    &language.get(),
                                                    "status.d29",
                                                    &[("next", next.clone())],
                                                ));
                                            }
                                        }>{move || i18n::t(&language.get(), "practice.reveal")}</button>
                                    </div>
                                </div>
                            }
                                .into_any()
                        } else if practice_mode.get() == PracticeMode::Spar {
                            view! {
                                <div class="engine-body">
                                    <div class="best">{move || spar_status.get()}</div>
                                    <div class="row-btns">
                                        <button on:click=start_spar>{move || i18n::t(&language.get(), "practice.new_game")}</button>
                                    </div>
                                </div>
                            }
                                .into_any()
                        } else {
                            view! {
                                <div class="engine-body">
                                    <div class="practice-stats">{move || match_status.get()}</div>
                                    <div class="muted">
                                        {move || {
                                            let lang = language.get();
                                            if match_result.get().is_empty() {
                                                let n = match_moves.with(Vec::len);
                                                i18n::tn(&lang, n, "practice.moves_1", "practice.moves", &[])
                                            } else {
                                                i18n::tf(&lang, "practice.result", &[("result", match_result.get())])
                                            }
                                        }}
                                    </div>
                                    <div class="match-moves">
                                        {move || {
                                            match_moves
                                                .get()
                                                .chunks(2)
                                                .enumerate()
                                                .map(|(i, pair)| {
                                                    view! {
                                                        <div class="match-move">
                                                            <span class="muted">{format!("{}.", i + 1)}</span>
                                                            <span>{pair[0].clone()}</span>
                                                            <span>{pair.get(1).cloned().unwrap_or_default()}</span>
                                                        </div>
                                                    }
                                                })
                                                .collect_view()
                                        }}
                                    </div>
                                    <div class="row-btns">
                                        <button on:click=start_match disabled=move || match_running.get()>
                                            {move || i18n::t(&language.get(), "common.start")}
                                        </button>
                                        <button on:click=pause_match>{move || i18n::t(&language.get(), "common.pause")}</button>
                                        <button on:click=reset_match>{move || i18n::t(&language.get(), "common.reset")}</button>
                                    </div>
                                </div>
                            }
                                .into_any()
                        }
                    }}
                </aside>
            </div>
        </section>
    }
    .into_any()
}

/// The row naming why the board ended a match, for the codes it gives.
fn over_key(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "checkmate" => "practice.over_checkmate",
        "stalemate" => "practice.over_stalemate",
        "fivefold_repetition" => "practice.over_fivefold",
        "seventy_five_move" => "practice.over_seventy_five",
        "proven_dead_position" => "practice.over_dead",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::over_key;

    #[test]
    fn every_end_the_board_reports_has_a_translated_name() {
        for reason in [
            "checkmate",
            "stalemate",
            "fivefold_repetition",
            "seventy_five_move",
            "proven_dead_position",
        ] {
            let key = over_key(reason).expect(reason);
            assert_ne!(
                crate::i18n::t("es", key),
                crate::i18n::t("en", key),
                "{reason}"
            );
        }
        assert_eq!(over_key("white_wins"), None);
    }
}
