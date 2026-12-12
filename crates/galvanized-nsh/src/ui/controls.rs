//! The app's controls with behavior of their own: [`Button`], styled from
//! the theme's per-variant state tokens.

use nsh_base::theme;
use nsh_core::{element::Reactive, prelude::*};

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

/// The look of the picker state [`Button::selected_when`] binds: unselected
/// rows read the quiet `muted` tokens, selected rows the main action's.
struct SelectedLook {
    rest: AdaptiveColor,
    foreground: AdaptiveColor,
}

fn selected_look(selected: bool) -> SelectedLook {
    if selected {
        SelectedLook {
            rest: theme().primary,
            foreground: theme().primary_foreground,
        }
    } else {
        SelectedLook {
            rest: theme().muted,
            foreground: theme().muted_foreground,
        }
    }
}

/// A press target styled as a button: variant tokens for rest / hover /
/// active, a light press scale for tactile feedback, and a disabled state
/// that removes the press handlers and dims the label.
///
/// The access pickers use [`Button::selected_when`]: the row reads as a
/// *selected button* — the main action's look while it holds, the muted
/// look otherwise — and carries the accessibility selected state.
#[derive(Clone)]
pub(crate) struct Button {
    label: Reactive<SharedString>,
    variant: ButtonVariant,
    selected: Option<Reactive<bool>>,
    disabled: Prop<bool>,
    on_press: Option<Listener<()>>,
    root: View,
}

impl Button {
    /// The main action's button: `label` pressing `on_press`.
    pub(crate) fn primary(
        label: impl IntoReactive<SharedString>,
        on_press: impl Into<Listener<()>>,
    ) -> Self {
        Self::of(label, on_press, ButtonVariant::Primary)
    }

    /// A quiet control fill.
    pub(crate) fn secondary(
        label: impl IntoReactive<SharedString>,
        on_press: impl Into<Listener<()>>,
    ) -> Self {
        Self::of(label, on_press, ButtonVariant::Secondary)
    }

    /// A destructive action's fill.
    pub(crate) fn danger(
        label: impl IntoReactive<SharedString>,
        on_press: impl Into<Listener<()>>,
    ) -> Self {
        Self::of(label, on_press, ButtonVariant::Danger)
    }

    /// A button of `variant`.
    fn of(
        label: impl IntoReactive<SharedString>,
        on_press: impl Into<Listener<()>>,
        variant: ButtonVariant,
    ) -> Self {
        Self {
            label: label.into_reactive(),
            variant,
            selected: None,
            disabled: false.into(),
            on_press: Some(on_press.into()),
            root: view(),
        }
    }

    /// Takes no presses.
    #[allow(
        dead_code,
        reason = "the builders' shared shape; the screens use labels"
    )]
    pub(crate) fn disabled(mut self, disabled: impl Into<Prop<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// A quiet control fill.
    #[allow(dead_code, reason = "builders keep their family")]
    pub(crate) fn secondary(self) -> Self {
        self.variant(ButtonVariant::Secondary)
    }

    /// A destructive action's fill.
    #[allow(dead_code, reason = "builders keep their family")]
    pub(crate) fn danger(self) -> Self {
        self.variant(ButtonVariant::Danger)
    }

    /// While `selected` holds, the button shows as the chosen picker row:
    /// the main action's look and the selected accessibility state; muted
    /// otherwise.
    pub(crate) fn selected_when(mut self, selected: impl IntoReactive<bool>) -> Self {
        self.selected = Some(selected.into_reactive());
        self
    }

    fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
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
            selected,
            disabled,
            on_press,
            root,
        } = self;
        let label = text(label)
            .text_size(px(14.0))
            .font_weight(FontWeight::MEDIUM);
        match selected {
            // The picker row: one look bound to the selection.
            Some(selected) => {
                let fg = selected.clone().map(|sel| selected_look(sel).foreground);
                root.disabled(disabled)
                    .px_4()
                    .py_2()
                    .rounded_md()
                    .bg(move || selected_look(selected.get()).rest)
                    .hover(|s| s.bg(move || theme().accent))
                    .active(|s| s.scale(0.97))
                    .disabled_style(|s| s.opacity(0.4))
                    .role(AccessibilityRole::Button)
                    .accessibility_state(move || AccessibilityState {
                        selected: selected.get(),
                        ..AccessibilityState::default()
                    })
                    .when_some(on_press, |v, press| v.on_press(press))
                    .child(label.text_color(fg))
            }
            None => {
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
                    .role(AccessibilityRole::Button)
                    .when_some(on_press, |v, press| v.on_press(press))
                    .child(label.text_color(variant.foreground()))
            }
        }
        .into_element()
    }
}
