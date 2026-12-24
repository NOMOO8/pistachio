//! What a hardware scan shows while it runs and what it found: in Add models → This device →
//! Deploy a new model, and in Settings → Image generation.

use std::time::Duration;

use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use local_models::hardware::Fact;

use crate::ui::download::progress_bar;
use widgets::spinner::turning_loader;
use widgets::{AppIcon, FadingText};

/// How long a scan of this computer takes at least, so its progress can be followed.
pub const SCAN_TIME: Duration = Duration::from_secs(2);

/// How full the bar of a scan is `elapsed` into it: full at [`SCAN_TIME`] once the scan
/// `found` what it looks for. A scan that takes longer slows near the end instead of standing
/// full.
pub fn scan_progress(elapsed: Duration, found: bool) -> f32 {
    let t = elapsed.as_secs_f32() / SCAN_TIME.as_secs_f32();
    if found || t <= 0.9 {
        t.min(1.)
    } else {
        0.99 - 0.09 * (-(t - 0.9) / 0.5).exp()
    }
}

/// A bar that fills while the hardware is scanned (scanning `since`; `found` once it ended),
/// saying what is looked at, beside a turning loader.
pub fn render_scanning(since: std::time::Instant, found: bool, cx: &App) -> AnyElement {
    const STEPS: [&str; 5] = [
        "Reading the processor…",
        "Measuring the memory…",
        "Looking for graphics…",
        "Checking the free disk…",
        "Looking for build tools…",
    ];
    let theme = cx.theme();
    let (border, muted) = (theme.border, theme.muted_foreground);
    let fill = widgets::theme::palette(cx).accent;
    let progress = scan_progress(since.elapsed(), found);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let step = ((progress * STEPS.len() as f32) as usize).min(STEPS.len() - 1);
    v_flex()
        .debug_selector(|| "scanning-hardware".into())
        .w_full()
        .gap_2()
        .px_3()
        .py_3()
        .rounded_lg()
        .border_1()
        .border_color(border)
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .text_xs()
                .child(turning_loader(fill).small())
                .child(div().flex_1().child(widgets::i18n::t(&(STEPS[step]))))
                .child(
                    div()
                        .text_color(muted)
                        .child(format!("{:.0}%", progress * 100.)),
                ),
        )
        .child(progress_bar(progress, cx))
        .into_any_element()
}

/// What the hardware scan found, a line each.
pub fn render_facts(facts: &[(Fact, String)], cx: &App) -> Div {
    let theme = cx.theme();
    let (border, muted) = (theme.border, theme.muted_foreground);
    v_flex()
        .w_full()
        .gap_1p5()
        .px_3()
        .py_2()
        .rounded_lg()
        .border_1()
        .border_color(border)
        .children(facts.iter().map(|(fact, value)| {
            let icon: Icon = match fact {
                Fact::Chip => IconName::Cpu.into(),
                Fact::Memory => AppIcon::MemoryStick.into(),
                Fact::Graphics => AppIcon::Gpu.into(),
                Fact::ForModels => AppIcon::Brain.into(),
                Fact::Disk => AppIcon::HardDrive.into(),
                Fact::System => AppIcon::Laptop.into(),
                Fact::Tools => AppIcon::Wrench.into(),
            };
            let name = fact.label();
            h_flex()
                .debug_selector(move || format!("hardware:{name}"))
                .w_full()
                .gap_2()
                .text_xs()
                .child(icon.small().text_color(muted))
                .child(div().w(px(84.)).flex_none().text_color(muted).child(name))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(FadingText::new(value.clone())),
                )
        }))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{SCAN_TIME, scan_progress};

    /// The bar fills in the scan's time, from empty, and stands full only once the scan ended.
    #[test]
    fn a_scan_fills_its_bar_in_its_time() {
        let at = |fraction: f32| SCAN_TIME.mul_f32(fraction);
        assert!(scan_progress(Duration::ZERO, false).abs() < 1e-6);
        assert!((scan_progress(at(0.5), false) - 0.5).abs() < 1e-6);
        assert!((scan_progress(at(0.5), true) - 0.5).abs() < 1e-6);
        assert!((scan_progress(at(1.), true) - 1.).abs() < 1e-6);
        assert!((scan_progress(at(3.), true) - 1.).abs() < 1e-6);
        // Still scanning: never full, always moving on.
        let mut last = 0.;
        for tenth in 1..100u16 {
            let now = scan_progress(at(f32::from(tenth) / 10.), false);
            assert!(now >= last && now < 1., "{tenth}: {now}");
            last = now;
        }
    }
}
