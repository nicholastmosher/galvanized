//! The app's notices: the session's failures (`error_msg`), as the base
//! toast stack — a [`nsh_base::ToastManager`] holds them, a
//! [`nsh_base::ToastStack`] lays them out (the stacking, the springs,
//! Escape, swipe-to-dismiss all its), and [`nsh_base::Toast`] is each one's
//! root; the look is the app's destructive tokens. The writes on
//! `error_msg` are untouched: an effect feeds the stack, so the app's one
//! error slot still means "the latest failure" while the layer queues up a
//! few and auto-dismisses.

use std::time::Duration;

use nsh_base::{
    Anchor, ToastManager, ToastMotion, ToastOptions, ToastStackState, ToastTransitionStatus, theme,
    toast, toast_stack,
};
use nsh_core::prelude::*;

/// How often the toasts' lifecycle advances while a toast is mounted.
const TICK: Duration = Duration::from_millis(50);
/// How long a notice stays before it dismisses itself.
const TIMEOUT: Duration = Duration::from_secs(5);
/// How many show at once (the rest queue behind them).
const LIMIT: usize = 3;

/// One mounted notice: its id, message and lifecycle phase, oldest first.
type Entry = (u64, String, ToastTransitionStatus);

/// The floating notice layer over the scroll (absolute, so it stays put).
pub(crate) fn notices_layer(error_msg: Signal<Option<String>>) -> View {
    let toasts = stored(ToastManager::<u64, String>::new(ToastMotion::sonner()));
    let shown = signal(Vec::<Entry>::new());
    let next = stored(1u64);
    let last = stored(None::<String>);
    let ticker = stored(None::<Spawned<()>>);
    let stack_state = ToastStackState::new();

    let sync = move || {
        toasts.with(|m| {
            shown.set(
                m.visible(LIMIT)
                    .map(|(id, message, status)| (*id, message.clone(), status))
                    .collect(),
            )
        })
    };
    // The dismiss of one notice (✕, a swipe, Escape, or its timeout): the
    // toast leaves, and the error slot clears (the dismisser saw it).
    let dismiss = move |id: u64| {
        toasts.with(|m| {
            m.dismiss(&id, nsh_core::time::now());
        });
        sync();
        error_msg.set(None);
    };
    // Push on every set: while the slot holds the same failure, the notice
    // is already up (or on its way out); a cleared-then-set-again slot
    // shows as a new notice, as the repeat failure it is.
    effect(move || match error_msg.get() {
        None => {
            last.with(|l| *l = None);
        }
        Some(error) => {
            let fresh = last.with(|l| l.as_deref() != Some(error.as_str()));
            if !fresh {
                return;
            }
            last.with(|l| *l = Some(error.clone()));
            let id = next.with(|n| {
                *n += 1;
                *n - 1
            });
            toasts.with(|m| {
                m.push(
                    id,
                    error,
                    ToastOptions::timeout(Some(TIMEOUT)),
                    nsh_core::time::now(),
                );
            });
            sync();
            ticker.with(|t| {
                if t.is_none() {
                    let tick = move || {
                        let paused = stack_state.is_expanded();
                        let changed =
                            toasts.with(|m| m.advance(nsh_core::time::now(), paused).changed);
                        if changed {
                            sync();
                        }
                        if toasts.with(|m| m.is_empty()) {
                            shown.set(Vec::new());
                        }
                    };
                    *t = Some(set_interval(TICK, tick));
                }
            });
        }
    });
    // The lifecycle tick stands down once nothing is mounted.
    effect(move || {
        if shown.get().is_empty()
            && let Some(task) = ticker.with(|t| t.take())
        {
            task.cancel();
        }
    });
    view()
        .absolute()
        .bottom(px(20.0))
        .right(px(20.0))
        .w(px(380.0))
        .pointer_events(PointerEvents::BoxNone)
        .child(
            toast_stack()
                .placement(Anchor::BottomRight)
                .state(stack_state)
                .w_full()
                // Escape while it holds notices: dismiss the newest live one.
                .on_cancel(move || {
                    let latest = shown
                        .get_untracked()
                        .into_iter()
                        .rev()
                        .find(|entry| entry.2 != ToastTransitionStatus::Ending)
                        .map(|entry| entry.0);
                    if let Some(id) = latest {
                        dismiss(id);
                    }
                })
                .child(each(
                    shown,
                    |entry: &Entry| entry.0,
                    move |item: ReadSignal<Entry>, _index: ReadSignal<usize>| {
                        let id = item.get_untracked().0;
                        let message = item.get_untracked().1;
                        let dismiss = {
                            let dismiss = dismiss.clone();
                            move || dismiss(id)
                        };
                        toast()
                            .transition_status(move || item.get().2)
                            .starting_class("opacity-0 translate-y-2")
                            .ending_class("opacity-0")
                            .swiping_class("transition-none")
                            .on_dismiss_request(dismiss.clone())
                            .w_full()
                            .transition_all()
                            .flex_row()
                            .items_start()
                            .gap(px(8.0))
                            .p(px(10.0))
                            .rounded_md()
                            .border_1()
                            .border_color(move || theme().destructive.opacity(0.4))
                            .bg(move || theme().destructive.opacity(0.12))
                            .child(
                                text(message)
                                    .flex_1()
                                    .text_size(px(14.0))
                                    .text_color(move || theme().destructive),
                            )
                            .child(
                                view()
                                    .role(AccessibilityRole::Button)
                                    .label("Dismiss")
                                    .on_press(dismiss)
                                    .child(
                                        text("✕")
                                            .text_size(px(12.0))
                                            .text_color(move || theme().destructive),
                                    ),
                            )
                    },
                )),
        )
}
