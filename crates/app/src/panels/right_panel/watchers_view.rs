//! The "Watchers" tab: the commands the agent watches with the `monitor` tool (see
//! [`sandbox::monitor`]), each with what wakes the agent, its last lines and a stop button; then
//! the ones that ended, and how many wake-ups the hour has left.

use std::fmt::Write as _;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use sandbox::monitor::{State, Watcher};

use super::{RightPanel, RightPanelEvent};
use widgets::theme::palette;
use widgets::{AppIcon, QuietButton as _};

/// Lines of output a running watcher shows.
const TAIL: usize = 6;

/// Milliseconds since the epoch, as the extension counts them.
pub(super) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| {
            u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
        })
}

/// "<1m", "12m", "2h 5m": minutes, which the tab's clock keeps current.
pub(super) fn elapsed(ms: u64) -> String {
    let minutes = ms / 60_000;
    match minutes {
        0 => "<1m".to_owned(),
        1..60 => format!("{minutes}m"),
        _ => format!("{}h {}m", minutes / 60, minutes % 60),
    }
}

/// The footer: the hour's wake-ups.
pub(super) fn wakes_line(state: &State) -> String {
    if state.paused_until.is_some() {
        widgets::i18n::tf(
            "Wake-ups wait: this hour's {} are used",
            &[&state.wakes_limit.to_string()],
        )
    } else {
        widgets::i18n::tf(
            "{} of {} wake-ups used this hour",
            &[
                &state.wakes_used.to_string(),
                &state.wakes_limit.to_string(),
            ],
        )
    }
}

pub(super) fn render(state: &State, cx: &mut Context<RightPanel>) -> AnyElement {
    let now = now_ms();
    let theme = cx.theme();
    let (muted, border, foreground) = (theme.muted_foreground, theme.border, theme.foreground);
    let running: Vec<&Watcher> = state.running().collect();
    let ended: Vec<&Watcher> = state
        .watchers
        .iter()
        .filter(|watcher| watcher.outcome().is_some())
        .rev()
        .collect();
    v_flex()
        .size_full()
        .child(
            v_flex()
                .id("watchers")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(running.iter().map(|watcher| running_row(watcher, now, cx)))
                .when(running.is_empty(), |this| {
                    this.child(
                        div()
                            .px_3()
                            .py_3()
                            .text_xs()
                            .text_color(muted)
                            .child(widgets::i18n::t("Nothing is being watched now.")),
                    )
                })
                .when(!ended.is_empty(), |this| {
                    this.child(
                        div()
                            .px_3()
                            .pt_3()
                            .pb_1()
                            .text_xs()
                            .text_color(muted)
                            .child(widgets::i18n::tf("Ended ({})", &[&ended.len().to_string()])),
                    )
                    .children(
                        ended
                            .iter()
                            .map(|watcher| ended_row(watcher, foreground, muted)),
                    )
                }),
        )
        .child(
            div()
                .flex_none()
                .px_3()
                .py_2()
                .border_t_1()
                .border_color(border)
                .text_xs()
                .text_color(muted)
                .child(wakes_line(state)),
        )
        .into_any_element()
}

fn running_row(watcher: &Watcher, now: u64, cx: &mut Context<RightPanel>) -> AnyElement {
    let theme = cx.theme();
    let (muted, border, foreground) = (theme.muted_foreground, theme.border, theme.foreground);
    let colors = palette(cx);
    let mono = theme.mono_font_family.clone();
    let id = watcher.id.clone();
    let mut wakes = watcher.wakes_when();
    if watcher.wakes > 0 {
        let _ = write!(
            wakes,
            " · {}",
            widgets::i18n::tf("woke {}×", &[&watcher.wakes.to_string()])
        );
    }
    let tail = &watcher.tail[watcher.tail.len().saturating_sub(TAIL)..];
    v_flex()
        .px_3()
        .py_2p5()
        .gap_1()
        .border_b_1()
        .border_color(border)
        .child(
            h_flex()
                .gap_2()
                .child(widgets::light(colors.success))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(foreground)
                        .child(watcher.label.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(muted)
                        .child(elapsed(now.saturating_sub(watcher.started_at))),
                )
                .child(
                    Button::new(SharedString::from(format!("stop-watcher-{}", watcher.id)))
                        .quiet(cx)
                        .xsmall()
                        .icon(IconName::Square)
                        .accessibility_label(widgets::i18n::t("Stop watching"))
                        .tooltip(widgets::i18n::t("Stop watching"))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(RightPanelEvent::StopWatcher(id.clone()));
                        })),
                ),
        )
        .child(
            div()
                .pl(px(15.))
                .min_w_0()
                .truncate()
                .font_family(mono.clone())
                .text_xs()
                .text_color(muted)
                .child(
                    watcher
                        .command
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                ),
        )
        .child(div().pl(px(15.)).text_xs().text_color(muted).child(wakes))
        .when(!tail.is_empty(), |this| {
            this.child(
                v_flex()
                    .ml(px(15.))
                    .mt_1()
                    .px_2()
                    .py_1p5()
                    .rounded_md()
                    .bg(colors.code_bg)
                    .font_family(mono)
                    .text_xs()
                    .text_color(muted)
                    .children(
                        tail.iter()
                            .map(|line| div().min_w_0().truncate().child(line.clone())),
                    ),
            )
        })
        .into_any_element()
}

fn ended_row(watcher: &Watcher, foreground: Hsla, muted: Hsla) -> AnyElement {
    let mut outcome = watcher.outcome().unwrap_or_default();
    if watcher.wakes > 0 {
        let _ = write!(
            outcome,
            " · {}",
            widgets::i18n::tf("woke {}×", &[&watcher.wakes.to_string()])
        );
    }
    h_flex()
        .px_3()
        .py_1()
        .gap_2()
        .text_xs()
        .child(
            div().flex_none().text_color(muted).child(
                Icon::from(if watcher.wakes > 0 {
                    AppIcon::Zap
                } else {
                    AppIcon::Radar
                })
                .xsmall(),
            ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(foreground)
                .child(watcher.label.clone()),
        )
        .child(div().flex_none().text_color(muted).child(outcome))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use sandbox::monitor::State;

    use super::{elapsed, wakes_line};

    #[test]
    fn elapsed_reads_at_a_glance() {
        assert_eq!(elapsed(0), "<1m");
        assert_eq!(elapsed(45_000), "<1m");
        assert_eq!(elapsed(12 * 60_000 + 5_000), "12m");
        assert_eq!(elapsed(2 * 3_600_000 + 5 * 60_000), "2h 5m");
    }

    #[test]
    fn the_footer_counts_the_hours_wake_ups() {
        let mut state = State {
            wakes_used: 1,
            wakes_limit: 6,
            ..State::default()
        };
        assert_eq!(wakes_line(&state), "1 of 6 wake-ups used this hour");
        state.paused_until = Some(1);
        assert_eq!(wakes_line(&state), "Wake-ups wait: this hour's 6 are used");
    }
}
