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

    /// Adds each of a row/list of content.
    pub(crate) fn children(mut self, children: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.content
            .extend(children.into_iter().map(|child| child.into_element()));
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

/// A small informational chip: a tabular mono-ish label on a muted tint.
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

/// The chart roles carry data-derived hues; the avatar picks one.
const AVATAR_ROLES: [&str; 5] = ["chart-1", "chart-2", "chart-3", "chart-4", "chart-5"];

/// The avatar's data hue for `seed` (a hex identity): one of the theme's
/// chart roles, picked by folding the seed — deterministic, local-only,
/// and a theme fact (the role list, not a call-site color).
pub(crate) fn avatar_hue(seed_hex: &str) -> impl Fn() -> AdaptiveColor + Clone + 'static {
    let index = seed_hex.bytes().take(16).fold(0u64, |acc, byte| {
        acc.wrapping_mul(31).wrapping_add(byte as u64)
    }) % AVATAR_ROLES.len() as u64;
    move || {
        theme()
            .color(AVATAR_ROLES[index as usize])
            .unwrap_or_else(|| theme().muted)
    }
}

/// The avatar's initial: the fallback label's first character, upper-cased.
pub(crate) fn avatar_initial(label: &str) -> String {
    let initial = label.chars().next().unwrap_or('#');
    initial.to_uppercase().to_string()
}

/// The identity avatar: an initial disc tinted from its data hue in the
/// established tinted-chip pattern (a fractional `hue` fill under a full
/// `hue` label), so contrast holds in both appearances. `size` sets the
/// disc; the initial scales with it.
pub(crate) fn avatar(
    initial: impl Into<String>,
    hue: impl Fn() -> AdaptiveColor + Clone + 'static,
    size: f32,
) -> View {
    let initial = initial.into();
    let fill = hue.clone();
    let label = text(initial)
        .text_size(px(size * 0.44))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(hue);
    view()
        .w(px(size))
        .h(px(size))
        .rounded_full()
        .bg(move || fill().opacity(0.18))
        .flex_row()
        .items_center()
        .justify_center()
        .child(label)
}

/// A live-state dot: a small circle carrying a semantic state color (the
/// theme's `up`/`faint`/`down` roles — read the role, never a literal).
pub(crate) fn status_dot(color: impl Fn() -> AdaptiveColor + 'static, size: f32) -> View {
    view().w(px(size)).h(px(size)).rounded_full().bg(color)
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
