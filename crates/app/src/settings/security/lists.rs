//! The list cards of the page: rows that scroll in a titled box, and the buttons to add and
//! remove them.

use super::*;

/// Rows a list shows; below them half of the next one fades out, and the list scrolls.
const LIST_ROWS_SHOWN: usize = 3;
/// The height of a row in a list.
const LIST_ROW: f32 = 38.;

/// A titled box holding a list and, under it, how to add to it. A long list shows its first
/// rows with half of the next one fading out, scrolls smoothly over them, and has a thin bar
/// saying where it is. Under the pointer, where it takes scrolling, its border lights up.
pub(super) fn list_card(
    id: &'static str,
    title: &'static str,
    description: &'static str,
    rows: Vec<AnyElement>,
    empty: &'static str,
    footer: AnyElement,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    // Under the pointer: grey-white, not the accent.
    let lit = theme.foreground;
    let count = rows.len();
    let scrolls = count > LIST_ROWS_SHOWN;
    #[allow(clippy::cast_precision_loss)] // a short list
    let total = count as f32 * LIST_ROW;
    #[allow(clippy::cast_precision_loss)]
    let viewport = (LIST_ROWS_SHOWN as f32 + 0.5) * LIST_ROW;
    let max = (total - viewport).max(0.);
    let offset = read(cx, |s| s.list_offsets.get(id).copied().unwrap_or(0.)).clamp(0., max);
    let separator = theme.border.opacity(0.6);
    let rows = rows.into_iter().enumerate().map(|(index, row)| {
        h_flex()
            .w_full()
            .h(px(LIST_ROW))
            .flex_none()
            .pl_3()
            .pr_4()
            .overflow_hidden()
            .when(index + 1 < count, |this| {
                this.border_b_1().border_color(separator)
            })
            .child(row)
    });
    let group = SharedString::from(format!("{id}-card"));
    let scrollbar = scrolls.then(|| {
        div()
            .absolute()
            .top(px(6.))
            .bottom(px(6.))
            .right(px(4.))
            .w(px(3.))
            .rounded_full()
            .bg(theme.border.opacity(0.35))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .w_full()
                    .top(relative(offset / total))
                    .h(relative(viewport / total))
                    .rounded_full()
                    .bg(theme.muted_foreground.opacity(0.5))
                    .group_hover(group.clone(), move |style| style.bg(lit.opacity(0.7))),
            )
    });
    // Fades where rows go on out of sight.
    let fade = |top: bool| {
        let (solid, clear) = (theme.background.opacity(0.92), theme.background.opacity(0.));
        let (from, to) = if top { (solid, clear) } else { (clear, solid) };
        div()
            .absolute()
            .left_0()
            .right_0()
            .h(px(LIST_ROW * 0.6))
            .map(|this| if top { this.top_0() } else { this.bottom_0() })
            .bg(linear_gradient(
                180.,
                linear_color_stop(from, 0.),
                linear_color_stop(to, 1.),
            ))
    };
    let list = div()
        .relative()
        .w_full()
        .when(count == 0, |this| {
            this.child(
                h_flex()
                    .w_full()
                    .justify_center()
                    .py_4()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(empty),
            )
        })
        .map(|this| {
            if scrolls {
                this.h(px(viewport)).overflow_hidden().child(
                    v_flex()
                        .absolute()
                        .left_0()
                        .w_full()
                        .top(px(-offset))
                        .children(rows),
                )
            } else {
                this.children(rows)
            }
        })
        .when(scrolls && offset > 0.5, |this| this.child(fade(true)))
        .when(scrolls && offset < max - 0.5, |this| {
            this.child(fade(false))
        })
        .children(scrollbar)
        .when(scrolls, |this| this.child(scroll_catcher(id, max)));
    v_flex()
        .w_full()
        .gap_1p5()
        .py_1()
        .debug_selector(move || id.into())
        .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(title))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(description),
        )
        .child(
            v_flex()
                .id(group.clone())
                .group(group)
                .w_full()
                .mt_1()
                .rounded_lg()
                .border_1()
                .border_color(theme.border)
                .bg(theme.background.opacity(0.6))
                .overflow_hidden()
                .hover(move |style| {
                    style.border_color(lit.opacity(0.4)).shadow(vec![BoxShadow {
                        color: lit.opacity(0.08),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(10.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                })
                .child(list)
                .child(
                    div()
                        .w_full()
                        .border_t_1()
                        .border_color(theme.border)
                        .px_3()
                        .py_2()
                        .child(footer),
                ),
        )
        .into_any_element()
}

/// Takes scrolling over a list before the Settings page does (in the capture phase: the page's
/// own scrolling would get it first otherwise), so the list moves; at its ends the page scrolls
/// as usual.
fn scroll_catcher(id: &'static str, max: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            // Only where the list can be seen (the page clips it while scrolling).
            let visible = window.content_mask().bounds.intersect(&bounds);
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || !visible.contains(&event.position) {
                    return;
                }
                let delta = event.delta.pixel_delta(window.line_height()).y;
                let took =
                    security(cx).update(cx, |s, cx| s.scroll_list(id, f32::from(delta), max, cx));
                if took {
                    cx.stop_propagation();
                    window.refresh();
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The round "+" in the middle of a list's footer.
pub(super) fn add_button(id: &'static str, tooltip: &'static str) -> Button {
    Button::new(id)
        .icon(IconName::Plus)
        .small()
        .outline()
        .rounded(px(999.))
        .tooltip(tooltip)
        .accessibility_label(tooltip)
}

/// The red trash can that removes a row.
pub(super) fn remove_button(id: SharedString, what: String, cx: &App) -> Stateful<Div> {
    let red = palette(cx).error;
    div()
        .id(id)
        .flex_none()
        .p_1()
        .rounded_md()
        .cursor_pointer()
        .hover(move |style| style.bg(red.opacity(0.14)))
        .child(Icon::from(AppIcon::Trash).small().text_color(red))
        .tooltip(move |window, cx| {
            component::tooltip::Tooltip::new(widgets::i18n::tf("Remove {}", &[&what.as_str()]))
                .build(window, cx)
        })
}
