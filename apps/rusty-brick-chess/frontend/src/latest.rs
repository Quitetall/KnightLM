//! Answers that arrive after the world moved on.
//!
//! An async request can finish after a newer request for the same thing was
//! made (click game A, then B: A's answer must not land on B), or after the
//! view that asked is gone (leave a tab while it loads). Reading one of a gone
//! view's signals panics and takes the whole app down; writing one is silently
//! dropped. `Tasks` ends a view's work with the view; `Latest` applies only the
//! newest answer: take a ticket before the request, and apply the answer only
//! if the ticket is still current. Checking a ticket never panics.
//!
//! Nothing else in the app spawns a task (a source rule checks this).

use leptos::prelude::*;
use leptos::task::{spawn_local, spawn_local_scoped_with_cancellation};

/// The async work of one view. Made by a statement at the top of the view
/// function, it holds that view's owner: a task spawned through it runs under
/// that owner and is cancelled when the view goes, whether the call comes from
/// the view itself, an event handler, an effect, a block the view redraws or
/// another task after an await.
///
/// Spawning under the owner current at the call binds a task to the innermost
/// block instead, and a redraw caused by the task's own answer cancels it half
/// done. That shipped three times: Play's model poll and test-bot start, and
/// Repertoire's next card.
#[derive(Clone, Copy)]
pub struct Tasks(StoredValue<Option<WeakOwner>>);

impl Tasks {
    pub fn new() -> Self {
        Self(StoredValue::new(
            Owner::current().map(|owner| owner.downgrade()),
        ))
    }

    /// Run `task` until it finishes or the view goes. Once the view is gone
    /// this does nothing: everything the task would touch is gone with it. Its
    /// reads are untracked, so an effect that starts it does not rerun on them.
    pub fn spawn(self, task: impl Future<Output = ()> + 'static) {
        let owner = self
            .0
            .try_with_value(|owner| owner.as_ref().and_then(WeakOwner::upgrade))
            .flatten();
        if let Some(owner) = owner {
            owner.with(|| untrack(|| spawn_local_scoped_with_cancellation(task)));
        }
    }
}

/// Run a task that must finish even if the view that started it goes: a
/// write, or a load into app state. After each await it checks an `alive()`
/// ticket, or reads with `try_`, before touching the view again.
pub fn spawn_detached(task: impl Future<Output = ()> + 'static) {
    spawn_local(task);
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
    use any_spawner::{CustomExecutor, Executor, PinnedFuture, PinnedLocalFuture};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::task::{Context, Poll, Waker};

    thread_local! {
        static QUEUE: RefCell<Vec<PinnedLocalFuture<()>>> = RefCell::default();
    }

    /// Spawned tasks wait in this thread's queue until `run` polls them.
    struct Queue;

    impl CustomExecutor for Queue {
        fn spawn(&self, _: PinnedFuture<()>) {
            unreachable!("the app spawns local tasks only")
        }
        fn spawn_local(&self, task: PinnedLocalFuture<()>) {
            QUEUE.with_borrow_mut(|queue| queue.push(task));
        }
        fn poll_local(&self) {}
    }

    fn use_queue() {
        // Set once per test thread; a second call is refused and changes nothing.
        let _ = Executor::init_local_custom_executor(Queue);
    }

    /// Poll every queued task once; the pending ones wait for the next run.
    fn run() {
        let mut cx = Context::from_waker(Waker::noop());
        let pending: Vec<_> = QUEUE
            .take()
            .into_iter()
            .filter_map(|mut task| task.as_mut().poll(&mut cx).is_pending().then_some(task))
            .collect();
        QUEUE.with_borrow_mut(|queue| queue.extend(pending));
    }

    /// A request whose answer arrives when the test says so.
    #[derive(Clone, Default)]
    struct Answer(Rc<Cell<bool>>);

    impl Answer {
        fn arrive(&self) {
            self.0.set(true);
        }

        async fn wait(self) {
            std::future::poll_fn(|_| {
                if self.0.get() {
                    Poll::Ready(())
                } else {
                    Poll::Pending
                }
            })
            .await;
        }
    }

    /// A task that waits for `answer`, then says it finished.
    fn load(answer: &Answer) -> (Rc<Cell<bool>>, impl Future<Output = ()> + 'static) {
        let finished = Rc::new(Cell::new(false));
        let (answer, done) = (answer.clone(), finished.clone());
        (finished, async move {
            answer.wait().await;
            done.set(true);
        })
    }

    #[test]
    fn a_task_started_in_a_redrawn_block_finishes_with_tasks_and_not_without() {
        use_queue();
        let view = Owner::new();
        view.with(|| {
            let tasks = Tasks::new();
            // A `move ||` block, a <Show> or a <For> row inside the view: an
            // owner of its own, under the view's.
            let block = Owner::new();
            let answer = Answer::default();
            let (old_done, old) = load(&answer);
            let (new_done, new) = load(&answer);
            block.with(|| {
                // An event handler in the block: the block's owner is current.
                spawn_local_scoped_with_cancellation(old);
                tasks.spawn(new);
            });
            run();
            // The block redraws while the answer is on its way (say, because
            // the click set a signal it reads): a rerun cleans its owner.
            block.cleanup();
            answer.arrive();
            run();
            assert!(!old_done.get(), "bound to the block, the task died with it");
            assert!(new_done.get(), "bound to the view, the task finished");
        });
    }

    #[test]
    fn a_views_tasks_end_with_the_view_and_none_start_after() {
        use_queue();
        let view = Owner::new();
        let tasks = view.with(Tasks::new);
        let answer = Answer::default();
        let (done, task) = load(&answer);
        // Spawned with no owner current, as after an await or in a timer.
        tasks.spawn(task);
        run();
        // The tab closes: its view's owner is cleaned.
        view.cleanup();
        answer.arrive();
        let (late_done, late) = load(&answer);
        tasks.spawn(late);
        run();
        assert!(!done.get());
        assert!(!late_done.get());
    }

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
