//! Downloads that are asked for: the button that says how much it is, and the dialog that says
//! what exactly is downloaded.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, IntoElement as _, ParentElement as _, SharedString, Styled as _, Window, div, px,
};

use widgets::dialog::open_form_dialog;
use widgets::theme::palette;
use widgets::{AppIcon, QuietButton as _};

/// `94 KB`, `639 MB`, `1.0 GB`.
#[allow(clippy::cast_precision_loss)] // display only
pub fn size_label(bytes: u64) -> String {
    let mb = bytes as f64 / 1_000_000.;
    if mb >= 1000. {
        format!("{:.1} GB", mb / 1000.)
    } else if bytes > 0 && mb < 1. {
        format!("{:.0} KB", mb * 1000.)
    } else {
        format!("{mb:.0} MB")
    }
}

/// One thing that is downloaded.
pub struct Part {
    pub icon: Icon,
    pub name: String,
    /// What it is for.
    pub note: String,
    pub size: u64,
    /// Its page, which the name links to.
    pub link: Option<String>,
}

/// What a download is.
pub struct Details {
    /// What it is good for.
    pub intro: String,
    pub parts: Vec<Part>,
    pub size: u64,
    pub disk_size: u64,
    /// Where it goes, and its license.
    pub note: String,
    /// The device it goes to, when it is not this computer.
    pub on: Option<String>,
}

impl Details {
    /// Checks that the parts are all that is downloaded.
    #[cfg(test)]
    pub fn assert_adds_up(&self) {
        assert!(self.parts.iter().all(|part| part.size > 0));
        let size: u64 = self.parts.iter().map(|part| part.size).sum();
        assert_eq!(size, self.size, "{}", self.intro);
        assert!(self.disk_size >= self.size);
        assert!(self.note.contains("License: "), "{}", self.note);
    }

    /// For a dialog.
    pub fn render(&self, cx: &App) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let parts = self.parts.iter().enumerate().map(|(ix, part)| {
            let name = match &part.link {
                Some(url) => {
                    widgets::web_link(("download-part", ix), part.name.clone(), url.clone(), cx)
                        .text_sm()
                        .into_any_element()
                }
                None => div().text_sm().child(part.name.clone()).into_any_element(),
            };
            h_flex()
                .w_full()
                .gap_3()
                .px_3()
                .py_2()
                .child(
                    part.icon
                        .clone()
                        .small()
                        .text_color(palette(cx).accent_icon),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(name)
                        .child(div().text_xs().text_color(muted).child(part.note.clone())),
                )
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(muted)
                        .child(size_label(part.size)),
                )
        });
        v_flex()
            .gap_3()
            .child(div().text_sm().text_color(muted).child(self.intro.clone()))
            .child(
                v_flex()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .px_3()
                            .pt_2()
                            .text_xs()
                            .text_color(muted)
                            .child(widgets::i18n::tf(
                                "Missing on {}",
                                &[&widgets::i18n::t(&(self.on.as_deref().unwrap_or("this computer")))],
                            )),
                    )
                    .children(parts)
                    .child(
                        h_flex()
                            .w_full()
                            .px_3()
                            .py_2()
                            .border_t_1()
                            .border_color(theme.border)
                            .text_sm()
                            .child(div().flex_1().child(widgets::i18n::t("Download")))
                            .child(widgets::i18n::tf(
                                "{} · {} on disk",
                                &[&size_label(self.size), &size_label(self.disk_size)],
                            )),
                    ),
            )
            .child(div().text_xs().text_color(muted).child(self.note.clone()))
    }
}

/// What a button that downloads `size` bytes says.
pub fn download_label(size: u64) -> String {
    widgets::i18n::tf("Download {}", &[&size_label(size)])
}

/// The button in a list that downloads `name`, after asking; "No internet" while the internet
/// cannot be reached, where a click asks again.
pub fn download_button(id: impl Into<SharedString>, name: &str, size: u64, cx: &App) -> Button {
    labeled_button(id, name, download_label(size), cx)
}

/// What a button that downloads `size` bytes and then runs what it got says.
pub fn download_and_run_label(size: u64) -> String {
    widgets::i18n::tf("Download and run {}", &[&size_label(size)])
}

/// The button in a list that downloads `name` and runs it, after asking; "No internet" while the
/// internet cannot be reached.
pub fn download_and_run_button(
    id: impl Into<SharedString>,
    name: &str,
    size: u64,
    cx: &App,
) -> Button {
    labeled_button(id, name, download_and_run_label(size), cx)
}

fn labeled_button(id: impl Into<SharedString>, name: &str, label: String, cx: &App) -> Button {
    offline_aware(
        Button::new(id.into())
            .icon(AppIcon::Download)
            .accessibility_label(format!("{label}, {name}"))
            .label(label),
        cx,
    )
    .outline()
    .xsmall()
}

/// `button`, which downloads, saying "No internet" while the internet cannot be reached. Its click
/// still goes through [`crate::app::online::when_online`], which asks again.
pub fn offline_aware(button: Button, cx: &App) -> Button {
    if crate::app::online::is_offline(cx) {
        button
            .icon(AppIcon::WifiOff)
            .label(crate::app::online::OFFLINE_LABEL)
            .accessibility_label(format!(
                "{}: nothing can be downloaded. Check again",
                crate::app::online::OFFLINE_LABEL
            ))
            .tooltip(crate::app::online::OFFLINE_NOTE)
    } else {
        button
    }
}

/// How fast a download goes: samples of its bytes, taken as its progress is drawn, by a key
/// that names the download.
mod meter {
    use std::cell::RefCell;
    use std::collections::{HashMap, VecDeque};
    use std::time::{Duration, Instant};

    /// The speed is averaged over this long, so it reads steadily.
    const WINDOW: Duration = Duration::from_secs(5);
    /// A speed is shown once this much is measured.
    const SHORTEST: Duration = Duration::from_millis(1200);
    /// Downloads not drawn for this long are forgotten.
    const FORGET: Duration = Duration::from_secs(120);

    thread_local! {
        static SAMPLES: RefCell<HashMap<String, VecDeque<(Instant, u64)>>> =
            RefCell::new(HashMap::new());
    }

    /// Bytes per second of the download `key`, now at `done` bytes; `None` until enough is
    /// measured.
    pub fn rate(key: &str, done: u64) -> Option<f64> {
        rate_at(key, done, Instant::now())
    }

    #[allow(clippy::cast_precision_loss)] // display only
    pub(super) fn rate_at(key: &str, done: u64, now: Instant) -> Option<f64> {
        SAMPLES.with(|samples| {
            let mut samples = samples.borrow_mut();
            samples.retain(|_, points| {
                points
                    .back()
                    .is_some_and(|(at, _)| now.duration_since(*at) < FORGET)
            });
            let points = samples.entry(key.to_owned()).or_default();
            // Started again, or another stage that counts from zero.
            if points.back().is_some_and(|(_, bytes)| done < *bytes) {
                points.clear();
            }
            points.push_back((now, done));
            while points.len() > 2
                && points
                    .get(1)
                    .is_some_and(|(at, _)| now.duration_since(*at) >= WINDOW)
            {
                points.pop_front();
            }
            let (first_at, first) = *points.front()?;
            let span = now.duration_since(first_at);
            (span >= SHORTEST).then(|| (done - first) as f64 / span.as_secs_f64())
        })
    }
}

/// `24 MB/s`.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // display only
pub fn speed_label(bytes_per_second: f64) -> String {
    format!("{}/s", size_label(bytes_per_second as u64))
}

/// `about 3 min left`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)] // display only
pub fn time_left(left: u64, bytes_per_second: f64) -> Option<String> {
    if bytes_per_second < 1_000. {
        return None;
    }
    let seconds = (left as f64 / bytes_per_second).ceil() as u64;
    Some(match seconds {
        0..10 => widgets::i18n::t("a few seconds left"),
        10..60 => {
            widgets::i18n::tf("about {} s left", &[&(seconds.div_ceil(5) * 5).to_string()])
        },
        60..3600 => {
            widgets::i18n::tf("about {} min left", &[&seconds.div_ceil(60).to_string()])
        }
        _ => widgets::i18n::tf(
            "about {} h {} min left",
            &[
                &(seconds / 3600).to_string(),
                &((seconds % 3600) / 60).to_string(),
            ],
        ),
    })
}

/// Speed and time left of the download `key` at `done` of `total` bytes, like
/// `24 MB/s · about 3 min left`, once it is measured.
pub fn rate_text(key: &str, done: u64, total: u64) -> Option<String> {
    let rate = meter::rate(key, done)?;
    let mut text = speed_label(rate);
    if let Some(left) = (total > done)
        .then(|| time_left(total - done, rate))
        .flatten()
    {
        text.push_str(" · ");
        text.push_str(&left);
    }
    Some(text)
}

/// What stops a download, from the × beside its bar.
pub type Cancel = Rc<dyn Fn(&mut Window, &mut App)>;

/// A download's progress as it goes: what it does and how far (percent), a bar, then how much of
/// how much, its speed and the time left; with `cancel`, an × beside the bar stops it. `key` names
/// the download, for its speed (and the ×'s id).
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)] // display only
pub fn transfer(
    key: &str,
    stage: impl Into<SharedString>,
    done: u64,
    total: u64,
    cancel: Option<Cancel>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let fraction = if total == 0 {
        0.
    } else {
        (done as f64 / total as f64).clamp(0., 1.) as f32
    };
    let amount = if total > 0 {
        widgets::i18n::tf("{} of {}", &[&size_label(done), &size_label(total)])
    } else if done > 0 {
        size_label(done)
    } else {
        widgets::i18n::t("Starting…")
    };
    let rate = rate_text(key, done, total);
    let lines = v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .text_xs()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.foreground)
                        .child(stage.into()),
                )
                .when(total > 0, |this| {
                    this.child(
                        div()
                            .flex_none()
                            .text_color(muted)
                            .child(format!("{:.0}%", fraction * 100.)),
                    )
                }),
        )
        .child(progress_bar(fraction, cx))
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .text_xs()
                .text_color(muted)
                .child(div().flex_1().min_w_0().truncate().child(amount))
                .when_some(rate, |this, rate| this.child(div().flex_none().child(rate))),
        );
    // The lines above and below the bar are as tall, so the × in the middle is level with it.
    h_flex()
        .w_full()
        .gap_2()
        .items_center()
        .child(lines)
        .when_some(cancel, |this, cancel| {
            this.child(
                Button::new(SharedString::from(format!("{key}-cancel")))
                    .icon(IconName::Close)
                    .ghost()
                    .xsmall()
                    .tooltip(widgets::i18n::t("Cancel the download"))
                    .accessibility_label(widgets::i18n::t("Cancel the download"))
                    .on_click(move |_, window, cx| cancel(window, cx)),
            )
        })
}

/// A thin bar `fraction` full.
pub fn progress_bar(fraction: f32, cx: &App) -> Div {
    div()
        .w_full()
        .h(px(6.))
        .rounded_full()
        .bg(cx.theme().border)
        .child(
            div()
                .h_full()
                .rounded_full()
                .bg(palette(cx).accent)
                .w(gpui_kit::relative(fraction.clamp(0., 1.))),
        )
}

/// Asks whether to download `name`, showing what that is; `start` is called on a yes.
pub fn ask_to_download(
    name: &str,
    details: Details,
    start: impl Fn(&mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let label = download_label(details.size);
    ask(
        widgets::i18n::tf("Download {}?", &[&name]),
        label,
        details,
        start,
        window,
        cx,
    );
}

/// Asks whether to download `name` and run it, showing what is downloaded; `start` is called on
/// a yes.
pub fn ask_to_download_and_run(
    name: &str,
    details: Details,
    start: impl Fn(&mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let label = download_and_run_label(details.size);
    ask(
        widgets::i18n::tf("Download and run {}?", &[&name]),
        label,
        details,
        start,
        window,
        cx,
    );
}

fn ask(
    title: String,
    label: String,
    details: Details,
    start: impl Fn(&mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let title: SharedString = title.into();
    // Asked only while the internet can be reached.
    crate::app::online::when_online(window, cx, move |window, cx| {
        open(title, label, details, start, window, cx);
    });
}

fn open(
    title: SharedString,
    label: String,
    details: Details,
    start: impl Fn(&mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    open_form_dialog(None, window, cx, move |dialog, _, cx| {
        let start = start.clone();
        dialog
            .title(title.clone())
            .w(px(540.))
            .child(details.render(cx))
            .footer(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("download-cancel")
                            .form_other(cx)
                            .icon(IconName::Close)
                            .label(widgets::i18n::t("Cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        offline_aware(
                            Button::new("download-start")
                                .form_action(cx)
                                .icon(AppIcon::Download)
                                .label(label.clone()),
                            cx,
                        )
                        .on_click(move |_, window, cx| {
                            let start = start.clone();
                            crate::app::online::when_online(window, cx, move |window, cx| {
                                window.close_dialog(cx);
                                start(cx);
                            });
                        }),
                    ),
            )
    });
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::TestAppContext;

    use super::{Details, Part, ask_to_download, download_label};
    use widgets::AppIcon;
    use widgets::dialog::testing::{click, draw, is_open, press, window};

    #[test]
    fn speed_and_time_left() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert_eq!(super::meter::rate_at("t", 0, at(0)), None);
        assert_eq!(
            super::meter::rate_at("t", 1_000_000, at(500)),
            None,
            "too soon"
        );
        let rate = super::meter::rate_at("t", 4_000_000, at(2_000)).unwrap();
        assert!((rate - 2_000_000.).abs() < 1., "{rate}");
        // Counting from zero again starts over.
        assert_eq!(super::meter::rate_at("t", 10, at(2_100)), None);
        assert_eq!(super::speed_label(24_300_000.), "24 MB/s");
        assert_eq!(super::time_left(100, 1.), None, "stalled");
        assert_eq!(
            super::time_left(5_000_000, 1_000_000.).as_deref(),
            Some("a few seconds left")
        );
        assert_eq!(
            super::time_left(42_000_000, 1_000_000.).as_deref(),
            Some("about 45 s left")
        );
        assert_eq!(
            super::time_left(170_000_000, 1_000_000.).as_deref(),
            Some("about 3 min left")
        );
        assert_eq!(
            super::time_left(4_000_000_000, 1_000_000.).as_deref(),
            Some("about 1 h 6 min left")
        );
    }

    #[test]
    fn labels_say_how_much() {
        assert_eq!(download_label(670_576_784), "Download 671 MB");
        assert_eq!(download_label(1_036_613_791), "Download 1.0 GB");
        assert_eq!(download_label(93_939), "Download 94 KB");
        assert_eq!(
            super::download_and_run_label(2_600_000_000),
            "Download and run 2.6 GB"
        );
    }

    /// Nothing is downloaded without a yes.
    #[gpui_kit::test]
    fn a_download_starts_on_a_yes(cx: &mut TestAppContext) {
        let cx = window(cx);
        let started = Rc::new(Cell::new(0));
        for (answer, times) in [("cancel", 0), ("escape", 0), ("start", 1)] {
            let started_by = started.clone();
            cx.update(|window, cx| {
                let details = Details {
                    on: None,
                    intro: "A model.".into(),
                    parts: vec![Part {
                        link: None,
                        icon: AppIcon::Brain.into(),
                        name: "Model".into(),
                        note: "All of it".into(),
                        size: 1_000_000,
                    }],
                    size: 1_000_000,
                    disk_size: 1_000_000,
                    note: "License: MIT.".into(),
                };
                let start = move |_: &mut _| started_by.set(started_by.get() + 1);
                ask_to_download("Model", details, start, window, cx);
            });
            cx.run_until_parked();
            draw(cx);
            assert!(is_open(cx));
            match answer {
                "cancel" => click("download-cancel", cx),
                "escape" => press("escape", cx),
                _ => click("download-start", cx),
            }
            cx.run_until_parked();
            assert!(!is_open(cx), "{answer}");
            assert_eq!(started.get(), times, "{answer}");
        }
    }

    #[test]
    fn size_labels() {
        assert_eq!(super::size_label(670_576_784), "671 MB");
        assert_eq!(super::size_label(1_036_613_791), "1.0 GB");
    }
}
