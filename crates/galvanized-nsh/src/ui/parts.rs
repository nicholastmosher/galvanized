//! The app's building blocks without state of their own: builders that
//! render to elements. Those with content take it with `.child(..)` /
//! `.children(..)`; those with a root to place take [`Styled`] methods for
//! it. Stateful controls live in [`crate::ui::controls`].

use std::time::Duration;

use nsh_base::theme;
use nsh_core::element::{IntoListener, PressEvent, StyleRefinement, input};
use nsh_core::prelude::*;

/// Delegates [`Styled`] to the builder's root view, and gives it
/// [`FluentBuilder`].
macro_rules! styled_root {
    ($($name:ident),*) => {$(
        impl Styled for $name {
            fn style(&mut self) -> &mut StyleRefinement {
                Styled::style(&mut self.root)
            }
        }

        impl FluentBuilder for $name {}
    )*};
}

/// Takes content: `.child(..)`, `.children(..)`. (Currently unused: the
/// screens' content is one-element or per-variant; kept for the builders'
/// shared shape as they grow.)
#[allow(unused)]
macro_rules! content {
    ($($name:ident),*) => {$(
        impl $name {
            /// Adds content.
            pub(crate) fn child(mut self, child: impl IntoElement) -> Self {
                self.content.push(child.into_element());
                self
            }

            /// Adds content (an `Option` adds one or none).
            #[allow(dead_code, reason = "made for every builder; not every screen passes content")]
            pub(crate) fn children(
                mut self,
                children: impl IntoIterator<Item = impl IntoElement>,
            ) -> Self {
                self.content
                    .extend(children.into_iter().map(IntoElement::into_element));
                self
            }
        }
    )*};
}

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

/// A dismissible notice: the error-norm surface that replaces the
/// dashboard's persistent banner. One message row (destructive text on a
/// destructive tint, with the destructive rim), press ✕ to dismiss.
///
/// The app places it as a floating layer over the scroll (absolute, so it
/// does not scroll away); the entrance motion is the motion pass's
/// inventory line.
pub(crate) struct Notice {
    pub(crate) message: Reactive<SharedString>,
    pub(crate) on_dismiss: Listener<PressEvent>,
    root: View,
}

styled_root!(Notice);

impl Notice {
    /// A notice `message`, dismissed through `on_dismiss`.
    pub(crate) fn new<M>(
        message: impl IntoReactive<SharedString>,
        on_dismiss: impl IntoListener<PressEvent, M>,
    ) -> Self {
        Self {
            message: message.into_reactive(),
            on_dismiss: on_dismiss.into_listener(),
            root: view(),
        }
    }

    /// A destructive notice of `error`, dismissed by its press target.
    pub(crate) fn error(error: Signal<Option<String>>) -> Self {
        Self::new(
            move || error.get().unwrap_or_default(),
            move || error.set(None),
        )
    }
}

impl IntoElement for Notice {
    fn into_element(self) -> AnyElement {
        let Self {
            message,
            on_dismiss,
            root,
        } = self;
        // The notice's entrance (motion pass): it rises from below its
        // final place with a fade, one ease-out, under a quarter second;
        // reduced motion puts it there at once.
        let fade = animated_value(0.0);
        let rise = animated_value(8.0);
        if reduce_motion() {
            fade.set(1.0);
            rise.set(0.0);
        } else {
            fade.timing(1.0, super::shell::ENTER_MS, Easing::EaseOut);
            rise.timing(0.0, super::shell::ENTER_MS, Easing::EaseOut);
        }
        root.bind_opacity(&fade)
            .bind_translate_y(&rise)
            .gap_2()
            .absolute()
            .bottom(px(20.0))
            .right(px(20.0))
            .max_w(px(380.0))
            .p(px(10.0))
            .rounded_md()
            .border_1()
            .border_color(move || theme().destructive.opacity(0.4))
            .bg(move || theme().destructive.opacity(0.12))
            .flex_row()
            .items_start()
            .gap(px(8.0))
            .child(
                text(message)
                    .flex_1()
                    .text_size(px(14.0))
                    .text_color(move || theme().destructive),
            )
            .child(
                text("✕")
                    .role(AccessibilityRole::Button)
                    .label("Dismiss")
                    .text_size(px(12.0))
                    .text_color(move || theme().destructive)
                    .on_press(on_dismiss),
            )
            .into_element()
    }
}
