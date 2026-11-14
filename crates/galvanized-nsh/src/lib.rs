//! The application's Rust UI, shared by the native and TSX entry points.
//!
//! The demo creates an [`AutomergeBinding`] backed by a local Automerge
//! document and shows two-way sync between the doc and the UI: editing the
//! title/body through button presses reconciles into the doc, and a
//! "Simulate Remote Change" button modifies the doc directly and rehydrates
//! the signal — the same path a real Subduction/Keyhive sync would take.

mod doc_binding;

use doc_binding::AutomergeBinding;
use nsh_base::theme;
use nsh_core::prelude::*;

/// Demo document data: a title and a body, stored in an Automerge doc.
#[derive(Clone, Default, PartialEq, autosurgeon::Hydrate, autosurgeon::Reconcile)]
pub struct DocData {
    title: String,
    body: String,
}

/// The components available to the TSX entry through `app/native`.
#[native_module("app/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

/// The application root: a demonstration of [`AutomergeBinding`].
///
/// Creates a local Automerge document, binds it to a signal, and shows:
/// - The hydrated title and body (updated when the signal changes).
/// - Buttons that edit the doc through `update` (local edits).
/// - A button that modifies the doc directly then rehydrates (simulated
///   remote change).
#[component]
pub fn App() -> impl IntoElement {
    let binding = AutomergeBinding::<DocData>::new();
    let data = binding.data();

    // Tracks how many local edits and simulated remote changes have been made.
    let local_edits = signal(0_u32);
    let remote_count = signal(0_u32);

    view()
        .flex_1()
        .bg(move || theme().background)
        .text_color(move || theme().foreground)
        .child(
            scroll().flex_1().child(
                view()
                    .gap_4()
                    .px_6()
                    .py_4()
                    // ── Header ──
                    .child(
                        text("GalvaniZed — Doc Binding Demo")
                            .text_size(px(20.0))
                            .text_color(move || theme().foreground),
                    )
                    // ── Document state display ──
                    .child(doc_state_view(data))
                    // ── Local edit buttons ──
                    .child(
                        view()
                            .gap_2()
                            .child(
                                text("Local Edits")
                                    .text_size(px(14.0))
                                    .text_color(move || theme().muted_foreground),
                            )
                            .child(text(move || format!("  Edits made: {}", local_edits.get())))
                            .child(
                                view()
                                    .flex_row()
                                    .gap_2()
                                    .child(action_button(
                                        "Set Title",
                                        move || theme().primary,
                                        move || theme().primary_foreground,
                                        {
                                            let b = binding.clone();
                                            move || {
                                                b.update(|d| {
                                                    d.title = "Hello, GalvaniZed!".to_string();
                                                });
                                                local_edits.update(|c| *c += 1);
                                            }
                                        },
                                    ))
                                    .child(action_button(
                                        "Append Body",
                                        move || theme().secondary,
                                        move || theme().secondary_foreground,
                                        {
                                            let b = binding.clone();
                                            move || {
                                                b.update(|d| {
                                                    if d.body.is_empty() {
                                                        d.body = "Hello!".to_string();
                                                    } else {
                                                        d.body.push_str("\nHello!");
                                                    }
                                                });
                                                local_edits.update(|c| *c += 1);
                                            }
                                        },
                                    )),
                            ),
                    )
                    // ── Simulated remote change ──
                    .child(
                        view()
                            .gap_2()
                            .child(
                                text("Remote Changes (simulated)")
                                    .text_size(px(14.0))
                                    .text_color(move || theme().muted_foreground),
                            )
                            .child(text(move || {
                                format!("  Remote changes: {}", remote_count.get())
                            }))
                            .child(action_button(
                                "Simulate Remote Change",
                                move || theme().accent,
                                move || theme().accent_foreground,
                                {
                                    let b = binding.clone();
                                    move || {
                                        // Modify the doc directly (as a remote peer would),
                                        // then rehydrate to push into the signal.
                                        b.modify_doc(|am| {
                                            let mut tx = am.transaction();
                                            let _ = autosurgeon::reconcile(
                                                &mut tx,
                                                &DocData {
                                                    title: "Remote Update!".to_string(),
                                                    body: "This came from a 'remote' peer."
                                                        .to_string(),
                                                },
                                            );
                                            let _ = tx.commit();
                                        });
                                        b.rehydrate();
                                        remote_count.update(|c| *c += 1);
                                    }
                                },
                            )),
                    )
                    // ── Clear ──
                    .child(action_button(
                        "Clear Document",
                        move || theme().destructive,
                        move || theme().popover_foreground,
                        {
                            let b = binding.clone();
                            move || {
                                b.update(|d| {
                                    d.title.clear();
                                    d.body.clear();
                                });
                                local_edits.update(|c| *c += 1);
                            }
                        },
                    ))
                    // ── How it works ──
                    .child(
                        view()
                            .gap_1()
                            .py_4()
                            .child(
                                text("How it works")
                                    .text_size(px(14.0))
                                    .text_color(move || theme().muted_foreground),
                            )
                            .child(
                                text(
                                    "• Local edits (Set Title, Append Body, Clear) call \
                                     binding.update(), which reconciles the value into the \
                                     Automerge doc and updates the signal.",
                                )
                                .text_size(px(13.0))
                                .text_color(move || theme().muted_foreground),
                            )
                            .child(
                                text(
                                    "• Simulate Remote Change modifies the doc directly \
                                     (bypassing the signal), then calls rehydrate() to push \
                                     the doc state back into the signal — the same path a real \
                                     Subduction sync would take.",
                                )
                                .text_size(px(13.0))
                                .text_color(move || theme().muted_foreground),
                            ),
                    ),
            ),
        )
}

/// Displays the current document state (title and body) from the signal.
fn doc_state_view(data: Signal<DocData>) -> impl IntoElement {
    view()
        .gap_2()
        .child(
            view()
                .gap_1()
                .child(
                    text("Title")
                        .text_size(px(14.0))
                        .text_color(move || theme().muted_foreground),
                )
                .child(text(move || {
                    let d = data.get();
                    if d.title.is_empty() {
                        "(empty)".to_string()
                    } else {
                        d.title.clone()
                    }
                })),
        )
        .child(
            view()
                .gap_1()
                .child(
                    text("Body")
                        .text_size(px(14.0))
                        .text_color(move || theme().muted_foreground),
                )
                .child(text(move || {
                    let d = data.get();
                    if d.body.is_empty() {
                        "(empty)".to_string()
                    } else {
                        d.body.clone()
                    }
                })),
        )
}

/// A simple press target styled as a button: background color + label.
fn action_button(
    label: &'static str,
    bg: impl Fn() -> AdaptiveColor + 'static,
    fg: impl Fn() -> AdaptiveColor + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    view()
        .px_4()
        .py_2()
        .rounded(px(8.0))
        .bg(bg)
        .child(text(label).text_color(fg))
        .on_press(on_press)
        .role(AccessibilityRole::Button)
}
