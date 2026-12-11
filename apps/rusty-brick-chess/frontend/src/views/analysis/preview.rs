//! An engine line played out on a board of its own, and the first moves of
//! the line under the pointer drawn on the game's board.

use crate::board::Board;
use crate::i18n;
use crate::model::AnalysisPosition;
use crate::views::AppState;
use leptos::prelude::*;

struct LinePreview {
    position: AnalysisPosition,
    moves: Vec<String>,
    fens: Vec<String>,
}

/// The page's engine-line preview. The engine pane makes its buttons; the
/// board column shows its board and arrows.
#[derive(Clone, Copy)]
pub(super) struct Preview {
    ctx: AppState,
    previewed: RwSignal<Option<LinePreview>>,
    preview_ply: RwSignal<usize>,
    /// The engine line under the pointer (or keyboard focus): its first moves
    /// are drawn on the board as numbered arrows, as Nibbler does.
    hovered: RwSignal<Vec<String>>,
}

impl Preview {
    pub(super) fn new(ctx: AppState) -> Self {
        let preview = Self {
            ctx,
            previewed: RwSignal::new(None),
            preview_ply: RwSignal::new(1),
            hovered: RwSignal::new(Vec::new()),
        };
        Effect::new(move |_| {
            ctx.analysis.analysis_position.track();
            super::is_detailed(ctx);
            preview.previewed.set(None);
        });
        Effect::new(move |_| {
            ctx.analysis.analysis_position.track();
            preview.hovered.set(Vec::new());
        });
        preview
    }

    /// Whether the preview board stands in for the game's board.
    pub(super) fn active(self) -> bool {
        super::is_detailed(self.ctx)
            && self.previewed.with(|line| {
                line.as_ref()
                    .is_some_and(|line| line.position == self.ctx.analysis.analysis_position.get())
            })
    }

    /// Arrows for the first moves of the line under the pointer.
    pub(super) fn arrows(self) -> Vec<brick_chess::Shape> {
        let brushes = ["green", "blue", "green"];
        self.hovered.with(|moves| {
            moves
                .iter()
                .take(3)
                .zip(brushes)
                .filter_map(|(uci, color)| {
                    // A drop (P@e4) has no from-square to draw from.
                    let (from, to) = crate::board::uci_squares(uci)?;
                    Some(brick_chess::Shape::Arrow {
                        from: from.to_owned(),
                        to: to.to_owned(),
                        color: color.into(),
                    })
                })
                .collect()
        })
    }

    /// One engine line: pointing at it draws its first moves, a click plays
    /// it out on the preview board.
    pub(super) fn button(self, moves: Vec<String>) -> impl IntoView {
        let Self {
            ctx,
            previewed,
            preview_ply,
            hovered,
        } = self;
        let language = ctx.settings.language;
        // Shown as numbered SAN from the position the line was computed for;
        // the raw UCI only if it does not replay (a stale or odd line).
        let label = {
            let position = ctx.analysis.analysis_position.get_untracked();
            crate::review::line_text(&position.fen, &moves, &position.variant)
                .unwrap_or_else(|| moves.join(" "))
        };
        let accessible_moves = label.clone();
        let selected_moves = moves.clone();
        view! {
            <button class="preview-engine-line" type="button"
                disabled=moves.is_empty()
                on:pointerenter={
                    let moves = moves.clone();
                    move |_| hovered.set(moves.clone())
                }
                on:focus={
                    let moves = moves.clone();
                    move |_| hovered.set(moves.clone())
                }
                on:pointerleave=move |_| hovered.set(Vec::new())
                on:blur=move |_| hovered.set(Vec::new())
                aria-label=move || format!("{} — {accessible_moves}", i18n::t(&language.get(), "analysis.preview_line"))
                aria-pressed=move || if self.active() && previewed.with(|line| line.as_ref().is_some_and(|line| line.moves == selected_moves)) { "true" } else { "false" }
                on:click=move |_| {
                    if self.active() && previewed.with_untracked(|line| line.as_ref().is_some_and(|line| line.moves == moves)) {
                        previewed.set(None);
                        return;
                    }
                    let position = ctx.analysis.analysis_position.get_untracked();
                    let fens = (!moves.is_empty())
                        .then(|| crate::review::play_line(&position.fen, &moves, &position.variant))
                        .flatten()
                        .map(|line| {
                            std::iter::once(position.fen.clone())
                                .chain(line.into_iter().map(|(_, fen)| fen))
                                .collect::<Vec<_>>()
                        });
                    if let Some(fens) = fens {
                        preview_ply.set(1);
                        previewed.set(Some(LinePreview { position, moves: moves.clone(), fens }));
                    } else {
                        previewed.set(None);
                        ctx.shell.status.set(i18n::t(&language.get(), "analysis.preview_invalid").into());
                    }
                }>
                <span class="pv">{label}</span>
            </button>
        }
    }

    /// The preview board and its steps, while a line is previewed.
    pub(super) fn board(self) -> impl IntoView {
        let Self {
            previewed,
            preview_ply,
            ..
        } = self;
        let language = self.ctx.settings.language;
        view! {
            <Show when=move || self.active()>
                <section class="engine-line-preview" aria-label=move || i18n::t(&language.get(), "analysis.preview_line")>
                    <div class="row-btns">
                        <button on:click=move |_| previewed.set(None)>
                            {move || i18n::t(&language.get(), "analysis.preview_return")}
                        </button>
                        <button disabled=move || preview_ply.get() == 0
                            on:click=move |_| preview_ply.update(|ply| *ply = ply.saturating_sub(1))>
                            {move || i18n::t(&language.get(), "board.previous")}
                        </button>
                        <button disabled=move || previewed.with(|line| line.as_ref().is_none_or(|line| preview_ply.get() >= line.moves.len()))
                            on:click=move |_| preview_ply.update(|ply| *ply += 1)>
                            {move || i18n::t(&language.get(), "board.next")}
                        </button>
                    </div>
                    <p role="status">{move || previewed.with(|line| {
                        line.as_ref().map_or_else(String::new, |line| {
                            let ply = preview_ply.get();
                            let move_text = ply.checked_sub(1).and_then(|index| line.moves.get(index)).cloned().unwrap_or_default();
                            i18n::tf(&language.get(), "analysis.preview_ply", &[
                                ("ply", ply.to_string()), ("count", line.moves.len().to_string()), ("move", move_text)
                            ])
                        })
                    })}</p>
                    <Board
                        pgn=Signal::derive(String::new)
                        board_only=true
                        read_only=true
                        load_fen=Signal::derive(move || previewed.with(|line| {
                            let line = line.as_ref()?;
                            let ply = preview_ply.get();
                            Some((line.fens.get(ply)?.clone(), line.position.variant.clone()))
                        }))
                    />
                </section>
            </Show>
        }
    }
}
