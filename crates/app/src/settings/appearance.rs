//! The fields of Settings → General that preview what they choose: the demo theme, code
//! colors and the working indicator.

use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::setting::{RenderOptions, SettingField};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex};
use gpui_kit::*;

use super::view::SettingsView;
use crate::app::settings::{AppSettings, ThemeChoice};
use widgets::code_colors::CodeColors;
use widgets::spinner::IndicatorStyle;

/// The Theme menu in demo mode: the stock dropdown's look, with items the demo cursor can
/// point at (see [`widgets::marks::menu_item`]).
pub(super) fn demo_theme_field() -> SettingField<SharedString> {
    SettingField::render(|options: &RenderOptions, _: &mut Window, cx: &mut App| {
        const CHOICES: [(ThemeChoice, &str, &str); 3] = [
            (ThemeChoice::System, "system", "Follow system"),
            (ThemeChoice::Light, "light", "Light"),
            (ThemeChoice::Dark, "dark", "Dark"),
        ];
        let current = cx.global::<AppSettings>().theme;
        let index = CHOICES
            .iter()
            .position(|(choice, ..)| *choice == current)
            .unwrap_or_default();
        let button = Button::new(("demo-theme", index))
            .label(CHOICES[index].2)
            .dropdown_caret(true)
            .outline()
            .with_size(options.size())
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for (choice, value, label) in CHOICES {
                    menu = menu.item(
                        widgets::marks::menu_item(label, format!("theme:{value}"))
                            .checked(choice == current)
                            .on_click(move |_, _, cx| {
                                AppSettings::update(cx, |s| s.theme = choice);
                            }),
                    );
                }
                menu
            });
        widgets::marks::mark("theme-picker", button)
    })
}

/// The Code colors picker: a dropdown whose rows preview their palette while the pointer is on
/// them; picking one saves it.
pub(super) fn code_colors_field(weak: WeakEntity<SettingsView>) -> SettingField<SharedString> {
    SettingField::render(
        move |options: &RenderOptions, _: &mut Window, cx: &mut App| {
            let current = cx.global::<AppSettings>().code_colors;
            let weak = weak.clone();
            Button::new("code-colors-picker")
                .label(current.label())
                .dropdown_caret(true)
                .outline()
                .with_size(options.size())
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, cx| {
                    // Back to the chosen palette when the menu closes, however it closes.
                    let on_dismiss = weak.clone();
                    cx.subscribe_self(move |_, _: &DismissEvent, cx| {
                        set_code_colors_hover(&on_dismiss, None, cx);
                    })
                    .detach();
                    for colors in CodeColors::ALL {
                        let (on_hover, on_click) = (weak.clone(), weak.clone());
                        menu = menu.item(
                            PopupMenuItem::element(move |_, _| {
                                let on_hover = on_hover.clone();
                                div()
                                    .id(SharedString::from(format!("code-colors-{}", colors.id())))
                                    .w_full()
                                    .on_hover(move |hovered, _, cx| {
                                        if *hovered {
                                            set_code_colors_hover(&on_hover, Some(colors), cx);
                                        }
                                    })
                                    .child(colors.label())
                            })
                            .checked(colors == current)
                            .on_click(move |_, _, cx| {
                                set_code_colors_hover(&on_click, None, cx);
                                AppSettings::update(cx, |s| s.code_colors = colors);
                            }),
                        );
                    }
                    menu
                })
        },
    )
}

/// The working-indicator picker: a menu of the styles; the preview below follows the pointer.
pub(super) fn indicator_field(weak: WeakEntity<SettingsView>) -> SettingField<SharedString> {
    SettingField::render(
        move |options: &RenderOptions, _: &mut Window, cx: &mut App| {
            let current = cx.global::<AppSettings>().working_indicator;
            let weak = weak.clone();
            Button::new("indicator-picker")
                .label(current.label())
                .dropdown_caret(true)
                .outline()
                .with_size(options.size())
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, cx| {
                    let on_dismiss = weak.clone();
                    cx.subscribe_self(move |_, _: &DismissEvent, cx| {
                        set_indicator_hover(&on_dismiss, None, cx);
                    })
                    .detach();
                    for style in IndicatorStyle::ALL {
                        let (on_hover, on_click) = (weak.clone(), weak.clone());
                        menu = menu.item(
                            PopupMenuItem::element(move |_, _| {
                                let on_hover = on_hover.clone();
                                div()
                                    .id(SharedString::from(format!("indicator-{}", style.id())))
                                    .w_full()
                                    .on_hover(move |hovered, _, cx| {
                                        if *hovered {
                                            set_indicator_hover(&on_hover, Some(style), cx);
                                        }
                                    })
                                    .child(style.label())
                            })
                            .checked(style == current)
                            .on_click(move |_, _, cx| {
                                set_indicator_hover(&on_click, None, cx);
                                AppSettings::update(cx, |s| s.working_indicator = style);
                            }),
                        );
                    }
                    menu
                })
        },
    )
}

fn set_indicator_hover(
    weak: &WeakEntity<SettingsView>,
    style: Option<IndicatorStyle>,
    cx: &mut App,
) {
    let _ = weak.update(cx, |view, cx| {
        if view.indicator_hover != style {
            view.indicator_hover = style;
            cx.notify();
        }
    });
}

/// The working indicator, live, as the chat shows it: the style under the pointer in the
/// picker, else the chosen one. It animates only while it is on screen: each draw marks it
/// drawn, and its repaint loop stops at the first tick it wasn't.
pub(super) fn indicator_preview(weak: &WeakEntity<SettingsView>, cx: &mut App) -> AnyElement {
    let Some(view) = weak.upgrade() else {
        return div().into_any_element();
    };
    let (hovered, drawn, ticking) = {
        let view = view.read(cx);
        (
            view.indicator_hover,
            view.indicator_drawn.clone(),
            view.indicator_ticking.clone(),
        )
    };
    drawn.set(true);
    if !ticking.replace(true) {
        let weak = weak.clone();
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor()
                    .timer(widgets::spinner::FRAME)
                    .await;
                if !drawn.replace(false) || weak.update(cx, |_, cx| cx.notify()).is_err() {
                    ticking.set(false);
                    break;
                }
            }
        })
        .detach();
    }
    let style = hovered.unwrap_or(cx.global::<AppSettings>().working_indicator);
    let theme = cx.theme();
    let accent = widgets::theme::palette(cx).accent;
    h_flex()
        .w_full()
        .justify_center()
        .items_center()
        .gap_1p5()
        .py_4()
        .rounded_lg()
        .bg(theme.background)
        .text_sm()
        .child(widgets::spinner::working_indicator(style, px(13.), accent))
        .child(widgets::spinner::working_label(
            style,
            widgets::i18n::t("Working…").into(),
            accent,
        ))
        .child(
            div()
                .text_color(theme.muted_foreground)
                .child(widgets::i18n::t("12s · esc to interrupt")),
        )
        .into_any_element()
}

fn set_code_colors_hover(
    weak: &WeakEntity<SettingsView>,
    colors: Option<CodeColors>,
    cx: &mut App,
) {
    let _ = weak.update(cx, |view, cx| {
        if view.code_colors_hover != colors {
            view.code_colors_hover = colors;
            cx.notify();
        }
    });
}

/// The Code colors preview: a Python snippet in `palette`, drawn like a chat code block but
/// without its language label.
pub(super) fn code_colors_preview(palette: CodeColors, cx: &App) -> AnyElement {
    const SNIPPET: &str = r#"from dataclasses import dataclass

@dataclass
class Model:
    """A model entry from models.json."""
    id: str
    context_window: int = 131_072
    reasoning: bool = True

    def label(self, short: bool = False) -> str | None:
        name = self.id.split("/")[-1]  # drop the provider
        return f"{name} ({self.context_window // 1024}k)" if not short else None"#;
    let theme = cx.theme();
    let syntax = widgets::theme::code_colors_syntax(palette, theme.mode.is_dark(), cx);
    div()
        .w_full()
        .px_4()
        .py_3()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.muted)
        .font_family(theme.mono_font_family.clone())
        .text_size(theme.mono_font_size)
        .child(StyledText::new(SNIPPET).with_highlights(highlight_python(SNIPPET, &syntax)))
        .into_any_element()
}

/// Syntax highlights for `code` (Python) in `syntax`'s colors.
fn highlight_python(
    code: &'static str,
    syntax: &component::highlighter::SyntaxColors,
) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    use component::highlighter::SyntaxHighlighter;
    use component::input::Rope;

    struct Colors<'a>(&'a component::highlighter::SyntaxColors);

    impl base::input::HighlightStyleResolver for Colors<'_> {
        fn style(&self, name: &str) -> Option<HighlightStyle> {
            self.0.style(name)
        }
    }

    thread_local! {
        // Parsed once: the snippet never changes, only the colors.
        static PYTHON: std::cell::RefCell<Option<SyntaxHighlighter>> =
            const { std::cell::RefCell::new(None) };
    }
    PYTHON.with(|cell| {
        let mut cell = cell.borrow_mut();
        let highlighter = cell.get_or_insert_with(|| {
            let mut highlighter = SyntaxHighlighter::new("python");
            highlighter.update(None, &Rope::from(code), None);
            highlighter
        });
        highlighter.styles(&(0..code.len()), &Colors(syntax))
    })
}
