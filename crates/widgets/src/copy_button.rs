//! A small copy-to-clipboard button with the app's hover style.
//!
//! gpui-kit's `Clipboard` uses the ghost style, whose hover is nearly invisible on code
//! backgrounds; this one uses [`QuietButton`](super::QuietButton) and shows a green check for
//! two seconds after copying.

use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _};
use gpui_kit::*;

use super::QuietButton as _;
use crate::theme::palette;

/// How long the check mark stays after copying.
const CONFIRM_FOR: Duration = Duration::from_secs(2);

#[derive(IntoElement)]
pub struct CopyButton {
    id: ElementId,
    value: SharedString,
    tooltip: SharedString,
    /// A word beside the icon, and its color.
    label: Option<(SharedString, Hsla)>,
}

impl CopyButton {
    pub fn new(id: impl Into<ElementId>, value: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            value: value.into(),
            tooltip: crate::i18n::t("Copy").into(),
            label: None,
        }
    }

    /// A word beside the icon ("Copy"), in `color`.
    #[must_use]
    pub fn label(mut self, label: impl Into<SharedString>, color: Hsla) -> Self {
        self.label = Some((label.into(), color));
        self
    }

    #[must_use]
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = tooltip.into();
        self
    }
}

#[derive(Default)]
struct CopyState {
    copied: bool,
}

impl RenderOnce for CopyButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| CopyState::default());
        let copied = state.read(cx).copied;
        let icon = if copied {
            Icon::new(IconName::Check).text_color(palette(cx).success)
        } else {
            Icon::new(IconName::Copy)
        };
        let value = self.value;
        let button = match self.label {
            Some((label, color)) => Button::new(self.id)
                .custom(
                    ButtonCustomVariant::new(cx)
                        .foreground(color)
                        .hover(cx.theme().secondary_hover)
                        .active(cx.theme().secondary_active),
                )
                .label(label),
            None => Button::new(self.id).quiet(cx),
        };
        button
            .xsmall()
            .icon(icon)
            .accessibility_label(if copied {
                crate::i18n::t("Copied").into()
            } else {
                self.tooltip.clone()
            })
            .tooltip(if copied {
                crate::i18n::t("Copied").into()
            } else {
                self.tooltip
            })
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                cx.write_to_clipboard(ClipboardItem::new_string(value.to_string()));
                state.update(cx, |state, cx| {
                    state.copied = true;
                    cx.notify();
                });
                let state = state.downgrade();
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(CONFIRM_FOR).await;
                    let _ = state.update(cx, |state, cx| {
                        state.copied = false;
                        cx.notify();
                    });
                })
                .detach();
            })
    }
}
