//! Choosing a device, shared by the dialogs that put something on one (a model, file sharing):
//! a choice card ("This device", "Another device") and the list of one's other devices, which
//! ends with adding another.

use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use widgets::{AppIcon, FadingText, QuietButton as _};

/// What a row of the list does with its device when clicked.
pub type OnDevice<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;

/// What "Add device" does.
pub type OnAdd = Rc<dyn Fn(&mut Window, &mut App)>;

/// Something to choose: what it is, more about it, and how it is at the end.
pub fn choice_card(
    id: String,
    icon: impl Into<Icon>,
    title: impl Into<SharedString>,
    detail: SharedString,
    end: Option<AnyElement>,
    chosen: bool,
    cx: &App,
) -> Button {
    let muted = cx.theme().muted_foreground;
    let title = title.into();
    Button::new(SharedString::from(id))
        .choice_card(chosen, cx)
        .h(px(40.))
        .accessibility_label(if detail.is_empty() {
            title.to_string()
        } else {
            format!("{title}, {detail}")
        })
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .gap_2p5()
                .child(icon.into().small().text_color(muted))
                .child(div().min_w_0().child(FadingText::new(title)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(muted)
                        .child(FadingText::new(detail)),
                )
                .children(end),
        )
}

/// One's other devices (`None` while they are looked for), to open, in one list that ends with
/// "Add device". `name` is what a device is called, and `detail` says more about it, after its
/// name.
pub fn device_list<T: Clone + 'static>(
    known: Option<&[T]>,
    name: impl Fn(&T) -> String,
    detail: impl Fn(&T) -> SharedString,
    on_open: OnDevice<T>,
    on_add: OnAdd,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let (border, hover, muted) = (theme.border, theme.secondary_hover, theme.muted_foreground);
    let blue = widgets::theme::palette(cx).info;
    let mut rows: Vec<AnyElement> = Vec::new();
    match known {
        None => rows.push(
            h_flex()
                .px_3()
                .py_2()
                .text_sm()
                .text_color(muted)
                .child(widgets::i18n::t("Looking for your devices…"))
                .into_any_element(),
        ),
        Some(known) => {
            for (ix, device) in known.iter().enumerate() {
                let name = name(device);
                let selector = format!("known:{name}");
                let detail = detail(device);
                let device = device.clone();
                let on_open = on_open.clone();
                rows.push(
                    h_flex()
                        .id(("known-device", ix))
                        .debug_selector(|| selector.clone())
                        .px_3()
                        .py_2()
                        .gap_2p5()
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .when(ix > 0, |this| this.border_t_1().border_color(border))
                        .child(Icon::from(AppIcon::Server).small().text_color(muted))
                        .child(div().flex_none().text_sm().child(name))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(muted)
                                .child(FadingText::new(detail)),
                        )
                        .child(Icon::new(IconName::ChevronRight).small().text_color(muted))
                        .on_click(move |_, window, cx| on_open(device.clone(), window, cx))
                        .into_any_element(),
                );
            }
        }
    }
    let first = rows.is_empty();
    rows.push(
        h_flex()
            .id("add-device")
            .debug_selector(|| "add-device".into())
            .px_3()
            .py_2()
            .gap_1p5()
            .justify_center()
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .when(!first, |this| this.border_t_1().border_color(border))
            .text_sm()
            .text_color(blue)
            .child(Icon::new(IconName::Plus).small().text_color(blue))
            .child(widgets::i18n::t("Add device"))
            .on_click(move |_, window, cx| on_add(window, cx))
            .into_any_element(),
    );
    v_flex()
        .gap_1p5()
        .child(div().text_xs().text_color(muted).child(widgets::i18n::t("Your devices")))
        .child(
            v_flex()
                .border_1()
                .border_color(border)
                .rounded_md()
                .overflow_hidden()
                .children(rows),
        )
}
