//! The start position a new chapter or board takes: the standard one, a FEN
//! typed in, or the position on the Analysis board.

use leptos::prelude::*;

use super::Page;

/// The FEN to send for `text`: `None` for the standard start, an error when
/// it is not a position a board can show. A Chess960 FEN is a position too;
/// the server reads its variant from it.
pub(super) fn checked_fen(text: &str) -> Result<Option<String>, ()> {
    let fen = text.trim();
    if fen.is_empty() {
        return Ok(None);
    }
    brick_chess::Widget::from_fen(fen)
        .map(|_| Some(fen.to_owned()))
        .map_err(drop)
}

/// A folded "Start position" field for `fen`, with a button that takes the
/// Analysis board's position.
pub(super) fn field(
    page: Page,
    fen: RwSignal<String>,
    disabled: impl Fn() -> bool + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let t = move |key: &'static str| page.t(key);
    let analysis = page.ctx.analysis.fen;
    let invalid = move || fen.with(|text| checked_fen(text).is_err());
    view! {
        <details class="study-fen">
            <summary>{move || t("study.start_position")}</summary>
            <input
                class="study-fen-input"
                placeholder=move || t("study.fen_placeholder")
                aria-label=move || t("study.start_position")
                aria-invalid=move || invalid().to_string()
                prop:disabled=disabled
                prop:value=move || fen.get()
                on:input=move |event| fen.set(event_target_value(&event))
            />
            <button
                type="button"
                class="study-fen-analysis"
                prop:disabled=move || disabled() || analysis.with(|f| f.trim().is_empty())
                on:click=move |_| fen.set(analysis.get_untracked())
            >{move || t("study.fen_from_analysis")}</button>
            <p class="study-fen-error muted" role="alert" hidden=move || !invalid()>
                {move || t("study.fen_invalid")}
            </p>
        </details>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_position_is_checked_before_it_is_sent() {
        assert_eq!(checked_fen("  "), Ok(None));
        let endgame = "8/8/8/8/8/8/k7/2K5 w - - 0 1";
        assert_eq!(
            checked_fen(&format!(" {endgame} ")),
            Ok(Some(endgame.into()))
        );
        let chess960 = "bbqnnrkr/pppppppp/8/8/8/8/PPPPPPPP/BBQNNRKR w HFhf - 0 1";
        assert_eq!(checked_fen(chess960), Ok(Some(chess960.into())));
        assert_eq!(checked_fen("rnbqkbnr/pppppppp w"), Err(()));
        assert_eq!(
            checked_fen("8/8/8/8/8/8/8/8 w - - 0 1"),
            Err(()),
            "no kings"
        );
    }
}
