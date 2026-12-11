//! Answers that arrive after the world moved on.
//!
//! An async request can finish after a newer request for the same thing was
//! made (click game A, then B: A's answer must not land on B), or after the
//! view that asked is gone (leave a tab while it loads). Reading one of a gone
//! view's signals panics and takes the whole app down; writing one is silently
//! dropped. `Latest` covers both: take a ticket before the request, and apply
//! the answer only if the ticket is still current. Checking a ticket never
//! panics.

use leptos::prelude::*;

/// Spawn a view's load: it is cancelled when the view that started it goes
/// away, so it can never read that view's signals after they are gone. A task
/// that must finish (a write, or a load into state that outlives the view) uses
/// `spawn_detached` instead, marked "Outlives the view" with the reason, and
/// checks an `alive()` ticket before touching the view again.
///
/// The view is the one whose code is running. After an `await` in a
/// `spawn_detached` task, or in a window listener, there is none, and what is
/// spawned there is never cancelled: check an `alive()` ticket first.
pub use leptos::task::spawn_local_scoped_with_cancellation as spawn_in_view;

/// Run a task that must finish even if the view that started it goes: a
/// write, or a load into app state. After each await it checks an `alive()`
/// ticket, or reads with `try_`, before touching the view again.
pub fn spawn_detached(task: impl Future<Output = ()> + 'static) {
    leptos::task::spawn_local(task);
}

/// A ticket that stays current for as long as the view that took it exists.
pub fn alive() -> Ticket {
    Latest::new().ticket()
}

/// Hands out request tickets; only the newest one is current, and none once
/// the owner that created the `Latest` is disposed.
#[derive(Clone, Copy)]
pub struct Latest(StoredValue<u64>);

impl Default for Latest {
    fn default() -> Self {
        Self::new()
    }
}

impl Latest {
    pub fn new() -> Self {
        Self(StoredValue::new(0))
    }

    /// A ticket for a new request; every earlier ticket goes stale.
    pub fn ticket(self) -> Ticket {
        let n = self
            .0
            .try_update_value(|n| {
                *n += 1;
                *n
            })
            .unwrap_or(0);
        Ticket { latest: self, n }
    }

    /// Make every outstanding ticket stale without starting a request (the
    /// thing they were for went away).
    pub fn cancel(self) {
        let _ = self.0.try_update_value(|n| *n += 1);
    }
}

/// One request's claim to apply its answer.
#[derive(Clone, Copy)]
pub struct Ticket {
    latest: Latest,
    n: u64,
}

impl Ticket {
    /// Still the newest request, and its owner still exists.
    pub fn current(self) -> bool {
        self.n != 0
            && self
                .latest
                .0
                .try_with_value(|n| *n == self.n)
                .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_newest_ticket_is_current() {
        let owner = Owner::new();
        owner.with(|| {
            let latest = Latest::new();
            let first = latest.ticket();
            assert!(first.current());
            let second = latest.ticket();
            assert!(!first.current());
            assert!(second.current());
            latest.cancel();
            assert!(!second.current());
        });
    }

    #[test]
    fn a_ticket_from_a_gone_view_is_stale_and_checking_it_does_not_panic() {
        let owner = Owner::new();
        let ticket = owner.with(|| Latest::new().ticket());
        assert!(ticket.current());
        drop(owner);
        assert!(!ticket.current());
        let latest = Owner::new().with(Latest::new);
        let _ = latest; // its owner is already gone
        assert!(!latest.ticket().current());
    }
}
