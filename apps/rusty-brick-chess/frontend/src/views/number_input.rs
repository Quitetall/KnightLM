//! Number boxes: what typing in one does, and what it settles on.

use std::str::FromStr;

use leptos::prelude::*;

fn parsed<T: FromStr>(text: &str) -> Option<T> {
    text.trim().parse().ok()
}

/// The value a number box settles on: the typed number held to the box's
/// range, or the value it had when the text is empty or not a number.
fn committed<T: FromStr + Ord>(text: &str, current: T, min: T, max: T) -> T {
    parsed(text).unwrap_or(current).clamp(min, max)
}

/// `on:input`: takes the text only when it is a number, so an emptied or
/// half-typed box is left alone rather than snapping to a default. It does not
/// clamp: typing 1500 into a 400 to 3000 box passes through "1".
pub(crate) fn on_number_input<T>(value: RwSignal<T>) -> impl Fn(leptos::ev::Event) + Copy + 'static
where
    T: FromStr + Send + Sync + 'static,
{
    move |ev| {
        if let Some(number) = parsed(&event_target_value(&ev)) {
            value.set(number);
        }
    }
}

/// `on:change`: settles the box on a number within `min..=max`, and always
/// sets it, so the box shows that number again.
pub(crate) fn on_number_commit<T>(
    value: RwSignal<T>,
    min: T,
    max: T,
) -> impl Fn(leptos::ev::Event) + Copy + 'static
where
    T: FromStr + Ord + Copy + Send + Sync + 'static,
{
    move |ev| {
        value.set(committed(
            &event_target_value(&ev),
            value.get_untracked(),
            min,
            max,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::committed;

    #[test]
    fn a_box_settles_on_a_number_in_its_range() {
        assert_eq!(committed("", 20, 1, 500), 20, "emptied: the value it had");
        assert_eq!(committed("abc", 20, 1, 500), 20);
        assert_eq!(committed("-", 1500, 400, 3000), 1500);
        assert_eq!(committed("99", 15, 1, 30), 30);
        assert_eq!(committed("0", 15, 1, 30), 1);
        assert_eq!(committed(" 7 ", 15, 1, 30), 7);
    }
}
