//! Drag ghost element helpers.

use super::*;

#[derive(Clone, Copy)]
pub(super) struct Drag {
    pub(super) from: usize,
    pub(super) pointer_id: i32,
    pub(super) size: f64,
    pub(super) start_x: f64,
    pub(super) start_y: f64,
}

pub(super) fn place_ghost(ghost: &web_sys::HtmlElement, size: f64) {
    let style = web_sys::HtmlElement::style(ghost);
    let _ = style.set_property("display", "block");
    let _ = style.set_property("width", &format!("{size}px"));
    let _ = style.set_property("height", &format!("{size}px"));
    let _ = style.set_property("transition", "none");
}

/// The hot path during a drag: one compositor-friendly transform write.
#[inline]
pub(super) fn move_ghost(ghost: &web_sys::HtmlElement, size: f64, x: f64, y: f64) {
    let _ = web_sys::HtmlElement::style(ghost).set_property(
        "transform",
        &format!("translate3d({}px,{}px,0)", x - size / 2.0, y - size / 2.0),
    );
}

pub(super) fn set_ghost_style(
    ghost: &web_sys::HtmlElement,
    size: f64,
    x: f64,
    y: f64,
    transition: Option<u32>,
) {
    place_ghost(ghost, size);
    let style = web_sys::HtmlElement::style(ghost);
    let _ = style.set_property(
        "transition",
        &transition
            .map(|ms| format!("transform {ms}ms ease-out"))
            .unwrap_or_else(|| "none".to_owned()),
    );
    move_ghost(ghost, size, x, y);
}

pub(super) fn ghost_element(node: &NodeRef<Div>) -> Option<web_sys::HtmlElement> {
    node.try_get_untracked()
        .flatten()
        .and_then(|ghost| ghost.dyn_into::<web_sys::HtmlElement>().ok())
}

pub(super) fn show_ghost(node: &NodeRef<Div>, html: &str, size: f64, x: f64, y: f64) {
    if let Some(ghost) = ghost_element(node) {
        ghost.set_inner_html(html);
        set_ghost_style(&ghost, size, x, y, None);
    }
}

pub(super) fn slide_ghost(node: &NodeRef<Div>, size: f64, x: f64, y: f64) {
    if let Some(ghost) = ghost_element(node) {
        set_ghost_style(&ghost, size, x, y, Some(110));
    }
}

pub(super) fn hide_ghost(node: &NodeRef<Div>) {
    if let Some(ghost) = ghost_element(node) {
        let _ = web_sys::HtmlElement::style(&ghost).set_property("display", "none");
    }
}
