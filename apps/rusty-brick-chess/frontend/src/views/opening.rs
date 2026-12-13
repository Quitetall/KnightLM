use crate::latest::{Latest, Tasks, spawn_detached};
use leptos::prelude::*;

use crate::api;
use crate::board::Board;
use crate::i18n;
use crate::model::*;
use crate::views::AnalysisState;
use crate::views::AppState;
use crate::views::OpeningState;
use crate::views::SettingsState;
use crate::views::ShellState;

pub fn opening(ctx: AppState) -> impl IntoView {
    let AnalysisState { fen, .. } = ctx.analysis;
    let ShellState { status, .. } = ctx.shell;
    let OpeningState {
        opening_fen,
        opening,
        opening_mode,
        opening_source,
        rep_board,
        rep_card,
        rep_color,
        rep_feedback,
        rep_id,
        rep_name,
        rep_pgn_input,
        rep_selected,
        reps,
        ..
    } = ctx.openings;
    let SettingsState { language, .. } = ctx.settings;
    let tasks = Tasks::new();
    let opening_request = Latest::new();
    // Any request, even for an emptied box, drops the answer on its way and
    // the table it would replace.
    let request_opening = move |f: String| {
        let request = opening_request.ticket();
        opening.set(None);
        if f.trim().is_empty() {
            return;
        }
        let src = opening_source.get_untracked();
        let source = (src != "local").then_some(src);
        tasks.spawn(async move {
            let result = api::explore(&f, source.as_deref()).await;
            if !request.current() {
                return;
            }
            match result {
                Ok(e) => opening.set(Some(e)),
                Err(e) => status.set(e),
            }
        });
    };
    // The explorer's own board: playing a move on it (or clicking one in the
    // table) explores the new position; exploring a typed FEN sets it up there.
    let explore_pgn = RwSignal::new(String::new());
    let explore_load = RwSignal::new({
        let start = opening_fen.get_untracked();
        (!start.trim().is_empty()).then(|| (start, "standard".to_owned()))
    });
    let explore_play = RwSignal::new(None::<String>);
    let show_fen = move |f: String| {
        explore_load.set(Some((f, "standard".to_owned())));
    };
    // The board reports only real changes of position (a refused FEN leaves
    // it where it was and reports nothing), so a report is a new position.
    let on_explore_position = move |f: String| {
        if opening_fen.get_untracked() != f {
            opening_fen.set(f.clone());
            request_opening(f);
        }
    };
    let play_continuation = move |uci: String| {
        explore_play.set(Some(uci));
    };
    // Open on what the board shows: the position you came with, or the start.
    {
        let start = opening_fen.get_untracked();
        let start = if start.trim().is_empty() {
            START_FEN.to_owned()
        } else {
            start
        };
        opening_fen.set(start.clone());
        request_opening(start);
    }
    let explore = move |_| {
        let f = opening_fen.get_untracked();
        show_fen(f.clone());
        request_opening(f);
    };
    let explorer = move || {
        view! {
            <div class="load">
                <input
                    type="text"
                    placeholder=move || i18n::t(&language.get(), "openings.fen_ph")
                    prop:value=move || opening_fen.get()
                    on:input=move |ev| opening_fen.set(event_target_value(&ev))
                />
                <button on:click=explore>{move || i18n::t(&language.get(), "openings.explore")}</button>
                <button
                    title=move || i18n::t(&language.get(), "openings.use_current")
                    on:click=move |_| {
                        let current = fen.get();
                        if !current.is_empty() {
                            opening_fen.set(current.clone());
                            show_fen(current.clone());
                            request_opening(current);
                        }
                    }
                >
                    {move || i18n::t(&language.get(), "analysis.current_board")}
                </button>
            </div>
            {move || {
                opening
                    .get()
                    .map(|o| {
                        let title = format!(
                            "{} {}",
                            o.eco.clone().unwrap_or_default(),
                            o.name.clone().unwrap_or_default(),
                        );
                        view! {
                            <div class="opening">
                                <div class="opening-name">{title}</div>
                                {o.continuations.is_empty().then(|| view! {
                                    <p class="explorer-empty">{move || i18n::t(&language.get(), "openings.empty")}</p>
                                })}
                                <div class="table open">
                                    <div class="row head">
                                        <span>{move || i18n::t(&language.get(), "db.move")}</span><span>{move || i18n::t(&language.get(), "db.games")}</span>
                                        <span>{move || i18n::side(&language.get(), true)}</span><span>{move || i18n::t(&language.get(), "db.draw")}</span><span>{move || i18n::side(&language.get(), false)}</span>
                                    </div>
                                    {o
                                        .continuations
                                        .into_iter()
                                        .map(|c| {
                                            // The result bar is drawn behind the row, so the
                                            // cells stay the plain counts.
                                            let total = (c.white + c.draw + c.black).max(1) as f64;
                                            let pct = |x: i64| x as f64 * 100.0 / total;
                                            let bar = format!("--w:{:.1}%;--d:{:.1}%", pct(c.white), pct(c.draw));
                                            let uci = c.uci.clone();
                                            let label = format!(
                                                "{}: {:.0}% / {:.0}% / {:.0}%",
                                                c.san, pct(c.white), pct(c.draw), pct(c.black),
                                            );
                                            view! {
                                                <div class="row" style=bar data-explorer-move=c.uci.clone()>
                                                    <span><button type="button" class="explorer-move" title=label
                                                        on:click=move |_| play_continuation(uci.clone())>{c.san}</button></span>
                                                    <span>{c.games.to_string()}</span>
                                                    <span>{c.white.to_string()}</span>
                                                    <span>{c.draw.to_string()}</span>
                                                    <span>{c.black.to_string()}</span>
                                                </div>
                                            }
                                        })
                                        .collect_view()}
                                </div>
                            </div>
                        }
                    })
            }}
        }
        .into_any()
    };

    let card_load = Latest::new();
    // The next card is on its way: the graded one on the board takes no move.
    let card_loading = RwSignal::new(false);
    // The card whose review is on its way: a second move on it is not graded.
    let reviewing = StoredValue::new(None::<i64>);
    let load_card = move |id: i64| {
        let ticket = card_load.ticket();
        // Never show one repertoire's card under another's orientation.
        if rep_id.get_untracked() != id {
            rep_card.set(None);
        }
        rep_id.set(id);
        card_loading.set(true);
        tasks.spawn(async move {
            let result = api::next_repertoire_card(id).await;
            if !ticket.current() {
                return;
            }
            card_loading.set(false);
            match result {
                Ok(Some(card)) => {
                    rep_feedback.set(String::new());
                    rep_board.set(line_pgn(&card.fen, &[], "standard"));
                    rep_card.set(Some(card));
                }
                Ok(None) => {
                    rep_card.set(None);
                    rep_feedback.set(i18n::t(&language.get(), "openings.no_due").into());
                }
                Err(e) => rep_feedback.set(e),
            }
        });
    };

    let next_card = move |_| load_card(rep_id.get_untracked());

    let create_rep = move |_: leptos::ev::MouseEvent| {
        let name = rep_name.get();
        if name.trim().is_empty() {
            return;
        }
        let color = rep_color.get_untracked();
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match api::create_repertoire(name.trim(), &color).await {
                Ok(r) => {
                    rep_name.set(String::new());
                    status.set(i18n::tf(
                        &language.get(),
                        "status.d16",
                        &[("name", r.name.clone())],
                    ));
                    rep_selected.set(r.id);
                    if let Ok(list) = api::repertoires().await {
                        reps.set(list);
                    }
                }
                Err(e) => status.set(e),
            }
        });
    };

    let delete_rep = move |id: i64| {
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match api::delete_repertoire(id).await {
                Ok(()) => {
                    if rep_id.get_untracked() == id {
                        card_load.cancel();
                        rep_card.set(None);
                    }
                    if let Ok(list) = api::repertoires().await {
                        reps.set(list);
                    }
                }
                Err(e) => status.set(e),
            }
        });
    };

    let import_rep = move |id: i64| {
        let pgn = rep_pgn_input.get();
        if pgn.trim().is_empty() {
            return;
        }
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            match api::import_repertoire_pgn(id, &pgn).await {
                Ok(n) => {
                    rep_pgn_input.set(String::new());
                    status.set(i18n::tf(
                        &language.get(),
                        "status.d17",
                        &[("n", n.to_string())],
                    ));
                    if let Ok(list) = api::repertoires().await {
                        reps.set(list);
                    }
                }
                Err(e) => status.set(e),
            }
        });
    };

    let on_rep_move = move |(uci, _san, _fen): (String, String, String)| {
        let Some(card) = rep_card.get_untracked() else {
            return;
        };
        if card_loading.get_untracked()
            || !rep_feedback.get_untracked().is_empty()
            || reviewing.get_value() == Some(card.id)
        {
            return;
        }
        reviewing.set_value(Some(card.id));
        let correct = uci == card.uci;
        let expected = card.san.clone();
        let card_id = card.id;
        // Outlives the view: a write is finished even if the view closes.
        spawn_detached(async move {
            let result = api::review_repertoire_card(card_id, correct).await;
            let _ = reviewing.try_update_value(|r| {
                if *r == Some(card_id) {
                    *r = None;
                }
            });
            // The answer is shown only on the card it grades.
            let still_open = rep_card.with_untracked(|c| c.as_ref().map(|c| c.id)) == Some(card_id);
            match result {
                Ok(updated) => {
                    if still_open {
                        let lang = language.get_untracked();
                        rep_feedback.set(if correct {
                            let days = updated.interval_days.max(1.0) as i64;
                            i18n::tn(&lang, days, "openings.correct_1", "openings.correct", &[])
                        } else {
                            i18n::tf(&lang, "openings.wrong", &[("san", expected)])
                        });
                        rep_card.set(Some(updated));
                    }
                    if let Ok(list) = api::repertoires().await {
                        reps.set(list);
                    }
                }
                Err(e) if still_open => rep_feedback.set(e),
                Err(e) => status.set(e),
            }
        });
    };

    view! {
        <div class="opening-shell">
            {move || {
                rep_card
                    .get()
                    .map(|card| {
                        view! {
                            <section class="analysis">
                                <div class="board-pane">
                                    <Board
                                        pgn=rep_board
                                        title=Signal::derive(move || i18n::t(&language.get(), "openings.rep_training").to_string())
                                        orientation=Signal::derive(move || {
                                            reps
                                                .get()
                                                .into_iter()
                                                .find(|r| r.id == rep_id.get())
                                                .map(|r| r.color)
                                                .unwrap_or_else(|| "white".into())
                                        })
                                        on_move=Callback::new(on_rep_move)
                                        interaction_disabled=Signal::derive(move || card_loading.get() || !rep_feedback.get().is_empty())
                                    />
                                </div>
                                <aside class="engine-pane">
                                    <div class="panel-head"><h2>{move || i18n::t(&language.get(), "openings.repertoire")}</h2></div>
                                    <div class="best">
                                        {move || i18n::t(
                                            &language.get(),
                                            if white_to_move(&card.fen) { "openings.play_white" } else { "openings.play_black" },
                                        )}
                                    </div>
                                    <div class="muted">{move || rep_feedback.get()}</div>
                                    <div class="row-btns">
                                        <button on:click=next_card>{move || i18n::t(&language.get(), "practice.next_card")}</button>
                                    </div>
                                </aside>
                            </section>
                        }
                    })
            }}
            <div class="opening-layout" data-mode=move || opening_mode.get().as_str()>
            <div class="opening-board" hidden=move || opening_mode.get() != OpeningMode::Explorer || rep_card.with(Option::is_some)>
                <Board
                    pgn=explore_pgn
                    title=Signal::derive(move || i18n::t(&language.get(), "openings.explorer").to_string())
                    on_position=Callback::new(on_explore_position)
                    load_fen=Signal::derive(move || explore_load.get())
                    play=Signal::derive(move || explore_play.get())
                    resize_key="openings"
                />
            </div>
            <section class="panel">
                <div class="panel-head">
                    <h2>{move || i18n::t(&language.get(), "nav.openings")}</h2>
                    <div class="row-btns">
                        <button
                            class=move || if opening_mode.get() == OpeningMode::Explorer { "chip active" } else { "chip" }
                            on:click=move |_| opening_mode.set(OpeningMode::Explorer)
                        >
                            {move || i18n::t(&language.get(), "openings.explorer")}
                        </button>
                        <button
                            class=move || if opening_mode.get() == OpeningMode::Repertoire { "chip active" } else { "chip" }
                            on:click=move |_| opening_mode.set(OpeningMode::Repertoire)
                        >
                            {move || i18n::t(&language.get(), "openings.repertoires")}
                        </button>
                    </div>
                </div>
                {move || {
                    if opening_mode.get() == OpeningMode::Explorer {
                        view! {
                            <div class="load">
                                <select
                                    prop:value=move || opening_source.get()
                                    on:change=move |ev| {
                                        opening_source.set(event_target_value(&ev));
                                        request_opening(opening_fen.get_untracked());
                                    }
                                >
                                    <option value="local">{move || i18n::t(&language.get(), "openings.local")}</option>
                                    <option value="lichess">{move || i18n::t(&language.get(), "openings.lichess")}</option>
                                    <option value="masters">{move || i18n::t(&language.get(), "openings.masters")}</option>
                                </select>
                            </div>
                            {explorer()}
                        }
                        .into_any()
                    } else {
                        view! {
                            <div class="dbs">
                                <input
                                    type="text"
                                    placeholder=move || i18n::t(&language.get(), "openings.rep_name")
                                    prop:value=move || rep_name.get()
                                    on:input=move |ev| rep_name.set(event_target_value(&ev))
                                />
                                <select
                                    prop:value=move || rep_color.get()
                                    on:change=move |ev| rep_color.set(event_target_value(&ev))
                                >
                                    <option value="white">{move || i18n::side(&language.get(), true)}</option>
                                    <option value="black">{move || i18n::side(&language.get(), false)}</option>
                                </select>
                                <button on:click=create_rep>{move || i18n::t(&language.get(), "common.create")}</button>
                            </div>
                            <div class="rep-list">
                                {move || {
                                    reps
                                        .get()
                                        .into_iter()
                                        .map(|r| {
                                            let id = r.id;
                                            let for_import = id;
                                            let for_delete = id;
                                            let for_train = id;
                                            view! {
                                                <div class="rep-row">
                                                    <span class="rep-name">
                                                        {move || {
                                                            let lang = language.get();
                                                            i18n::tf(&lang, "openings.rep_row", &[
                                                                ("name", r.name.clone()),
                                                                ("color", i18n::side(&lang, r.color != "black").to_owned()),
                                                                ("cards", r.cards.to_string()),
                                                                ("due", r.due.to_string()),
                                                            ])
                                                        }}
                                                    </span>
                                                    <button on:click=move |_| load_card(for_train)>
                                                        {move || i18n::t(&language.get(), "openings.train")}
                                                    </button>
                                                    <button on:click=move |_| rep_selected.set(for_import)>
                                                        {move || i18n::t(&language.get(), "db.import_pgn")}
                                                    </button>
                                                    <button on:click=move |_| delete_rep(for_delete)>
                                                        {move || i18n::t(&language.get(), "common.delete")}
                                                    </button>
                                                </div>
                                            }
                                        })
                                        .collect_view()
                                }}
                            </div>
                            {move || {
                                let id = rep_selected.get();
                                (id > 0)
                                    .then(|| {
                                        view! {
                                            <div class="pgn-box">
                                                <textarea
                                                    placeholder=move || i18n::t(&language.get(), "openings.rep_paste")
                                                    prop:value=move || rep_pgn_input.get()
                                                    on:input=move |ev| rep_pgn_input.set(event_target_value(&ev))
                                                ></textarea>
                                                <button on:click=move |_| import_rep(id)>
                                                    {move || i18n::t(&language.get(), "openings.import_into")}
                                                </button>
                                            </div>
                                        }
                                    })
                            }}
                            <div class="panel-sub">{move || i18n::t(&language.get(), "openings.training")}</div>
                            <div class="muted">
                                {move || rep_feedback.get()}
                            </div>
                            <div class="row-btns">
                                <button on:click=next_card>{move || i18n::t(&language.get(), "practice.next_card")}</button>
                                {move || {
                                    rep_card
                                        .get()
                                        .map(|card| {
                                            view! {
                                                <span class="muted">
                                                    {i18n::tf(&language.get(), "openings.card_stats", &[
                                                        ("ease", format!("{:.2}", card.ease)),
                                                        ("reviews", card.reviews.to_string()),
                                                        ("lapses", card.lapses.to_string()),
                                                    ])}
                                                </span>
                                            }
                                        })
                                }}
                            </div>
                        }
                        .into_any()
                    }
                }}
            </section>
            </div>
        </div>
    }
    .into_any()
}
