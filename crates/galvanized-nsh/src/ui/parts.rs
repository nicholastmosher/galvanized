//! The app's building blocks without state of their own: builders that
//! render to elements. Those with content take it with `.child(..)` /
//! `.children(..)`; those with a root to place take [`Styled`] methods for
//! it. Stateful controls live in [`crate::ui::controls`].

use std::time::Duration;

use nsh_base::theme;
use nsh_core::element::{IntoListener, PressEvent, input};
use nsh_core::prelude::*;

/// A titled section with content: the title reads as a screen-reader
/// header, so assistive users can jump between sections.
pub(crate) struct Section {
    title: &'static str,
    content: Vec<AnyElement>,
    action: Option<AnyElement>,
    root: View,
}

impl Section {
    /// A section titled `title`.
    pub(crate) fn new(title: &'static str) -> Self {
        Self {
            title,
            content: Vec::new(),
            action: None,
            root: view(),
        }
    }

    /// Adds content.
    pub(crate) fn child(mut self, child: impl IntoElement) -> Self {
        self.content.push(child.into_element());
        self
    }

    /// A control in the header's corner (the title's row, right end).
    pub(crate) fn with_action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_element());
        self
    }
}

impl IntoElement for Section {
    fn into_element(self) -> AnyElement {
        let Self {
            title,
            content,
            action,
            root,
        } = self;
        let header = view()
            .flex_row()
            .items_center()
            .gap_2()
            .child(
                text(title)
                    .role(AccessibilityRole::Header)
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .letter_spacing(px(1.2))
                    .uppercase()
                    .text_color(move || theme().muted_foreground),
            )
            .child(view().flex_1())
            .children(action);
        root.p_4()
            .gap_3()
            .rounded_lg()
            .border_1()
            .border_color(move || theme().border)
            .bg(move || theme().card)
            .child(header)
            .children(
                content
                    .into_iter()
                    .map(|child| child.into_element())
                    .collect::<Vec<_>>(),
            )
            .into_element()
    }
}

/// A small informational chip: a tabular mono-ish label on a muted tint
/// (`badge`), or the accent-tinted chip state surfaces use (`badge_accent`).
/// Badges label facts — a row's id prefix, a live state — they never
/// button or link.
pub(crate) fn badge(label: impl IntoReactive<SharedString>) -> View {
    view()
        .px_2()
        .py(px(2.0))
        .rounded_sm()
        .bg(move || theme().muted)
        .child(
            text(label)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().muted_foreground)
                .tabular_nums()
                .when_some(theme().font_mono.clone(), |t, mono| t.font_family(mono)),
        )
}

/// The accent (connected-style) chip: primary-tinted fill, primary text.
pub(crate) fn badge_accent(label: impl IntoReactive<SharedString>) -> View {
    view()
        .px_2()
        .py(px(2.0))
        .rounded_sm()
        .bg(move || theme().primary.opacity(0.18))
        .child(
            text(label)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().primary)
                .tabular_nums()
                .when_some(theme().font_mono.clone(), |t, mono| t.font_family(mono)),
        )
}

/// The document id badge
/// A text field on the app's `input` border, with the focus ring's color.
pub(crate) fn field_input(value: Signal<String>) -> Input {
    input()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(move || theme().input)
        .bg(move || theme().card)
        .focus(move |s| s.border_color(theme().ring))
        .value(move || value.get())
        .on_change(move |v: &str| value.set(v.to_owned()))
}

/// A clickable hex identifier that copies the full value to the clipboard:
/// truncated `max`-char display, hover and press feedback, a "Copied!"
/// flash on a tinted fill, and tabular figures.
pub(crate) fn hex_text(full_hex: impl Into<String>, max: usize) -> View {
    let full_hex = full_hex.into();
    let display = truncate_hex(&full_hex, max);
    let copied = signal(false);

    view()
        .px_2()
        .py_1()
        .rounded_sm()
        .border_1()
        .border_color(move || theme().border)
        .bg(move || {
            if copied.get() {
                theme().primary.opacity(0.25)
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(|s| s.bg(move || theme().muted))
        .active(|s| s.bg(move || theme().accent))
        .child(
            text(move || {
                if copied.get() {
                    SharedString::from("Copied!")
                } else {
                    SharedString::from(display.clone())
                }
            })
            .text_color(move || {
                if copied.get() {
                    theme().foreground
                } else {
                    theme().muted_foreground
                }
            })
            .tabular_nums()
            .when_some(theme().font_mono.clone(), |t, mono| t.font_family(mono)),
        )
        .on_press(move || {
            set_clipboard(full_hex.clone());
            copied.set(true);
            set_timeout(Duration::from_millis(1500), move || {
                copied.set(false);
            });
        })
        .role(AccessibilityRole::Button)
        .label("Click to copy")
}

/// Truncate a hex string to `max` chars — no ellipsis, so badge columns
/// line up (the caller renders truncation semantics).
pub(crate) fn truncate_hex(hex: &str, max: usize) -> String {
    hex[..max.min(hex.len())].to_string()
}

/// The app's access-level word for a key hive [`keyline::power::Power`]
/// (the share views' picker labels).
pub(crate) fn power_label(power: Option<keyline::power::Power>) -> String {
    use keyline::power::Power;
    match power {
        Some(Power::Admin) => "Admin".to_string(),
        Some(Power::Edit) => "Edit".to_string(),
        Some(Power::Read) => "Read".to_string(),
        Some(Power::Relay) => "Relay".to_string(),
        None => "None".to_string(),
    }
}

/// The document id badge: an automerge-yellow hairline, the id's prefix on
/// the muted tier; press copies the full anchor. Used where a press target
/// can carry (the documents list).
pub(crate) fn badge_doc<M>(
    label: impl IntoReactive<SharedString>,
    on_copy: impl IntoListener<PressEvent, M>,
) -> View {
    view()
        .px_2()
        .py(px(2.0))
        .rounded_sm()
        .border_1()
        .border_color(AdaptiveColor::rgb(0xffcc33, 0xffcc33))
        .role(AccessibilityRole::Button)
        .label("Copy document ID")
        .on_press(on_copy)
        .child(
            text(label)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().muted_foreground)
                .tabular_nums()
                .when_some(theme().font_mono.clone(), |t, mono| t.font_family(mono)),
        )
}
