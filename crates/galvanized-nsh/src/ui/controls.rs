//! The app's controls with behavior of their own: [`Button`], styled from
//! the theme's per-variant state tokens.

use nsh_base::{ButtonElement, ToggleElement, button, theme, toggle};
use nsh_core::element::StyleRefinement;
use nsh_core::prelude::*;

/// A [`Button`]'s look: its filled variant's tokens.
///
/// A variant's rest/hover/active colors read the theme's state tokens
/// (`primary-hover`, `primary-active`, …), so states are theme facts, not
/// opacity fades of one color. What the theme does not set falls back to a
/// translucent version of the variant's fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ButtonVariant {
    /// The main action's fill.
    #[default]
    Primary,
    /// A quiet control fill.
    Secondary,
    /// A destructive action's fill.
    Danger,
}

impl ButtonVariant {
    fn rest(self) -> AdaptiveColor {
        match self {
            ButtonVariant::Primary => theme().primary,
            ButtonVariant::Secondary => theme().secondary,
            ButtonVariant::Danger => theme().destructive,
        }
    }

    fn hover(self) -> AdaptiveColor {
        match self {
            ButtonVariant::Primary => theme()
                .color("primary-hover")
                .unwrap_or_else(|| theme().primary.opacity(0.85)),
            ButtonVariant::Secondary => theme()
                .color("secondary-hover")
                .unwrap_or_else(|| theme().secondary.opacity(0.85)),
            ButtonVariant::Danger => theme()
                .color("destructive-hover")
                .unwrap_or_else(|| theme().destructive.opacity(0.85)),
        }
    }

    fn active(self) -> AdaptiveColor {
        match self {
            ButtonVariant::Primary => theme()
                .color("primary-active")
                .unwrap_or_else(|| theme().primary.opacity(0.6)),
            ButtonVariant::Secondary => theme()
                .color("secondary-active")
                .unwrap_or_else(|| theme().secondary.opacity(0.6)),
            ButtonVariant::Danger => theme()
                .color("destructive-active")
                .unwrap_or_else(|| theme().destructive.opacity(0.6)),
        }
    }

    fn foreground(self) -> AdaptiveColor {
        match self {
            ButtonVariant::Primary => theme().primary_foreground,
            ButtonVariant::Secondary => theme().secondary_foreground,
            // The destructive fill's text: the theme pairs it with the fill.
            ButtonVariant::Danger => theme()
                .color("destructive-foreground")
                .unwrap_or_else(|| AdaptiveColor::rgb(0xffffff, 0xffffff)),
        }
    }
}

/// One position of an access picker, on the base [`nsh_base::Toggle`]: the
/// chosen level raised on the primary color, the rest on the muted tier —
/// the established picker shape. `pressed` reads live, so a pick settles
/// its highlight without a re-render; a [`nsh_base::ToggleGroup`] around
/// the positions carries them, with its roving arrow keys between them.
pub(crate) fn access_pick(
    label: &'static str,
    pressed: impl Fn() -> bool + Clone + 'static,
    on_change: impl Fn(&bool) + Clone + 'static,
) -> ToggleElement {
    let pressed_for_bg = pressed.clone();
    let pressed_for_fg = pressed;
    toggle()
        .pressed(pressed_for_bg.clone())
        .on_change(on_change)
        .px_4()
        .py_2()
        .rounded_md()
        .bg(move || {
            if pressed_for_bg() {
                theme().primary
            } else {
                theme().muted
            }
        })
        .hover(|s| s.bg(move || theme().accent))
        .active(|s| s.scale(0.97))
        .child(
            text(label)
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if pressed_for_fg() {
                        theme().primary_foreground
                    } else {
                        theme().muted_foreground
                    }
                }),
        )
}

/// A press target styled as a button, on the base [`nsh_base::button`] (its
/// presses, disabled state and the button role are its): the variant
/// tokens for rest / hover / active, a light press scale for tactile
/// feedback, and a disabled state that dims the label. (A saving's
/// “Saving…' label stays the app's; `busy` is a later wiring.)
pub(crate) struct Button {
    label: Reactive<SharedString>,
    variant: ButtonVariant,
    disabled: Prop<bool>,
    on_press: Option<Listener<()>>,
    root: ButtonElement,
}

impl Button {
    /// The main action's button: `label` pressing `on_press`.
    pub(crate) fn primary<M>(
        label: impl IntoReactive<SharedString>,
        on_press: impl IntoListener<(), M>,
    ) -> Self {
        Self::of(label, on_press, ButtonVariant::Primary)
    }

    /// A quiet control fill.
    pub(crate) fn secondary<M>(
        label: impl IntoReactive<SharedString>,
        on_press: impl IntoListener<(), M>,
    ) -> Self {
        Self::of(label, on_press, ButtonVariant::Secondary)
    }

    /// A destructive action's fill.
    pub(crate) fn danger<M>(
        label: impl IntoReactive<SharedString>,
        on_press: impl IntoListener<(), M>,
    ) -> Self {
        Self::of(label, on_press, ButtonVariant::Danger)
    }

    /// A button of `variant`.
    fn of<M>(
        label: impl IntoReactive<SharedString>,
        on_press: impl IntoListener<(), M>,
        variant: ButtonVariant,
    ) -> Self {
        Self {
            label: label.into_reactive(),
            variant,
            disabled: false.into(),
            on_press: Some(on_press.into_listener()),
            root: button(),
        }
    }

    /// Takes no presses.
    pub(crate) fn disabled(mut self, disabled: impl Into<Prop<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        Styled::style(&mut self.root)
    }
}

impl FluentBuilder for Button {}

impl IntoElement for Button {
    fn into_element(self) -> AnyElement {
        let Self {
            label,
            variant,
            disabled,
            on_press,
            root,
        } = self;
        let label = text(label)
            .text_size(px(14.0))
            .font_weight(FontWeight::MEDIUM);
        let hover = variant.hover();
        let active = variant.active();
        root.disabled(disabled)
            .px_4()
            .py_2()
            .rounded_md()
            .bg(variant.rest())
            .hover(move |s| s.bg(hover))
            .active(move |s| s.scale(0.97).bg(active))
            .disabled_style(|s| s.opacity(0.4))
            .when_some(on_press, |v, press| v.on_press(press))
            .child(label.text_color(variant.foreground()))
            .into_element()
    }
}
