//! The `generate_image` call in the chat: a picture card instead of a tool row. While the model
//! draws, it shows each step's preview sharpening, with a progress bar and Stop; then the
//! finished picture, which opens in the viewer.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use base64::Engine as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;
use transcript::{Image, ToolBlock, ToolStatus, format_duration};

use super::images;
use crate::pi::session::PiSession;
use widgets::AppIcon;
use widgets::theme::Palette;

/// The widest the picture is shown.
const MAX_WIDTH: f32 = 384.;
/// The corners of the picture, inside the frame's (which is a pixel larger, for its border).
const CORNER: f32 = 7.;

/// What a click on the card's line does.
pub type Toggle = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// What the card needs from the chat's row.
pub struct CardContext<'a> {
    pub id: ElementId,
    pub session: Entity<PiSession>,
    /// Whether the request (the prompt as the model wrote it) is shown in full.
    pub expanded: bool,
    /// Shows or hides it: a click on the card's line.
    pub toggle: Toggle,
    pub palette: Palette,
    pub muted: Hsla,
    pub border: Hsla,
    pub app: &'a App,
}

/// What the tool reported so far (see the extension's `Details`).
struct Progress {
    stage: String,
    step: u64,
    total: u64,
    width: u64,
    height: u64,
    elapsed_ms: u64,
    path: Option<String>,
    seed: Option<u64>,
    model: String,
}

impl Progress {
    fn of(tool: &ToolBlock) -> Self {
        let details = tool.details.as_ref().unwrap_or(&Value::Null);
        let number = |key: &str| details.get(key).and_then(Value::as_u64).unwrap_or(0);
        Self {
            stage: details
                .get("stage")
                .and_then(Value::as_str)
                .unwrap_or("starting")
                .to_owned(),
            step: number("step"),
            total: number("total"),
            width: number("width"),
            height: number("height"),
            elapsed_ms: number("elapsedMs"),
            path: details
                .get("path")
                .and_then(Value::as_str)
                .map(str::to_owned),
            seed: details.get("seed").and_then(Value::as_u64),
            model: details
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        }
    }

    /// How far the picture is: the sampling steps, then a little for the decoding.
    #[allow(clippy::cast_precision_loss)] // display only
    fn fraction(&self) -> f32 {
        match self.stage.as_str() {
            "sampling" if self.total > 0 => (self.step as f32 / self.total as f32) * 0.9,
            "vae_decode" | "encoding" | "done" => 0.95,
            _ => 0.,
        }
    }
}

pub fn render(tool: &ToolBlock, cx: &CardContext<'_>) -> AnyElement {
    let progress = Progress::of(tool);
    let running = matches!(
        tool.status,
        ToolStatus::Running | ToolStatus::Pending | ToolStatus::Streaming
    );
    let prompt = tool
        .args
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let title = match tool.status {
        ToolStatus::Done => widgets::i18n::t("Made a picture"),
        ToolStatus::Failed => widgets::i18n::t("Could not make the picture"),
        ToolStatus::Cancelled => widgets::i18n::t("Picture stopped"),
        _ => widgets::i18n::t("Making a picture"),
    };
    #[allow(clippy::cast_precision_loss)]
    let aspect = if progress.width > 0 && progress.height > 0 {
        progress.height as f32 / progress.width as f32
    } else {
        1.
    };
    let (width, height) = (MAX_WIDTH, MAX_WIDTH * aspect);
    let toggle = cx.toggle.clone();
    let foreground = cx.app.theme().foreground;
    let header = h_flex()
        .id(ElementId::Name(format!("{:?}-line", cx.id).into()))
        .role(Role::Button)
        .aria_label(SharedString::from(format!("{title}: {prompt}")))
        .aria_expanded(cx.expanded)
        .gap_2()
        .items_start()
        .text_sm()
        .cursor_pointer()
        .on_click(move |event, window, cx| toggle(event, window, cx))
        .child(
            Icon::from(AppIcon::Image)
                .small()
                .mt(px(2.))
                .text_color(if running {
                    cx.palette
                        .accent
                        .opacity(widgets::spinner::running_opacity())
                } else if tool.status == ToolStatus::Failed {
                    cx.palette.error
                } else {
                    cx.muted
                }),
        )
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::MEDIUM)
                .text_color(cx.muted)
                .child(title),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_color(cx.palette.subtle)
                .hover(move |style| style.text_color(foreground))
                .child(prompt.clone()),
        )
        .child(
            Icon::new(if cx.expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .xsmall()
            .mt(px(4.))
            .text_color(cx.palette.subtle),
        );
    let request = cx.expanded.then(|| request(tool, &prompt, cx));

    let picture = picture(tool, &progress, running, width, height, cx);
    let footer: AnyElement = if running {
        let fraction = progress.fraction();
        let elapsed = format_duration(std::time::Duration::from_millis(progress.elapsed_ms));
        let status = if tool.output.trim().is_empty() {
            widgets::i18n::t("Starting…")
        } else {
            tool.output.trim().to_owned()
        };
        let session = cx.session.clone();
        v_flex()
            .w(px(width + 2.))
            .gap_1()
            .child(crate::ui::download::progress_bar(fraction, cx.app))
            .child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .text_color(cx.muted)
                    .child(div().flex_1().child(status))
                    .child(elapsed)
                    .child(
                        Button::new("image-card-stop")
                            .label(widgets::i18n::t("Stop"))
                            .ghost()
                            .xsmall()
                            .on_click(move |_, _, cx| {
                                session.update(cx, |session, cx| session.interrupt(cx));
                            }),
                    ),
            )
            .into_any_element()
    } else if tool.status == ToolStatus::Done {
        let mut facts = Vec::new();
        if progress.width > 0 {
            facts.push(format!("{} × {}", progress.width, progress.height));
        }
        if !progress.model.is_empty() {
            facts.push(progress.model.clone());
        }
        if let Some(seed) = progress.seed {
            facts.push(format!("seed {seed}"));
        }
        if let Some(ms) = tool.duration_ms {
            facts.push(format_duration(std::time::Duration::from_millis(ms)));
        }
        v_flex()
            .w(px(width + 2.))
            .text_xs()
            .text_color(cx.muted)
            .child(facts.join(" · "))
            .when_some(progress.path.clone(), |this, path| {
                this.child(div().truncate().text_color(cx.palette.subtle).child(path))
            })
            .into_any_element()
    } else {
        div()
            .w(px(width + 2.))
            .text_xs()
            .text_color(if tool.status == ToolStatus::Failed {
                cx.palette.error
            } else {
                cx.muted
            })
            .child(tool.output.trim().to_owned())
            .into_any_element()
    };
    v_flex()
        .w_full()
        .gap_2()
        .child(header)
        .children(request)
        // The picture and what is under it, in the middle of the conversation.
        .child(
            v_flex()
                .w_full()
                .items_center()
                .gap_2()
                .children(picture)
                .child(footer),
        )
        .into_any_element()
}

/// What the model asked for, as it wrote it: the prompt in full, with the shape and where to save
/// the picture when it gave them.
fn request(tool: &ToolBlock, prompt: &str, cx: &CardContext<'_>) -> AnyElement {
    let arg = |key: &str| {
        tool.args
            .get(key)
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
    };
    let mut facts = Vec::new();
    if let Some(shape) = arg("shape") {
        facts.push(widgets::i18n::tf("Shape: {}", &[&shape]));
    }
    if let Some(path) = arg("path") {
        facts.push(widgets::i18n::tf("Save to: {}", &[&path]));
    }
    let theme = cx.app.theme();
    v_flex()
        .ml(px(21.))
        .gap_1p5()
        .px_3()
        .py_2p5()
        .rounded_md()
        .border_l_2()
        .border_color(cx.palette.accent.opacity(0.7))
        .bg(theme.muted)
        .child(
            h_flex()
                .gap_2()
                .text_xs()
                .text_color(cx.muted)
                .child(div().flex_1().child(widgets::i18n::t("The prompt the model sent")))
                .child(
                    widgets::CopyButton::new(
                        ElementId::Name(format!("{:?}-copy-prompt", cx.id).into()),
                        prompt.to_owned(),
                    )
                    .tooltip(widgets::i18n::t("Copy the prompt")),
                ),
        )
        .child(
            div()
                .text_sm()
                .text_color(theme.foreground)
                .child(prompt.to_owned()),
        )
        .when(!facts.is_empty(), |this| {
            this.child(
                div()
                    .text_xs()
                    .text_color(cx.muted)
                    .child(facts.join(" · ")),
            )
        })
        .into_any_element()
}

/// The picture: the finished one, or the latest preview, or an empty frame while it starts.
fn picture(
    tool: &ToolBlock,
    progress: &Progress,
    running: bool,
    width: f32,
    height: f32,
    cx: &CardContext<'_>,
) -> Option<AnyElement> {
    // The border goes around the picture, so the picture keeps its whole size and corners.
    let frame = div()
        .id(cx.id.clone())
        .relative()
        .w(px(width + 2.))
        .h(px(height + 2.))
        .rounded_lg()
        .overflow_hidden()
        .border_1()
        .border_color(cx.border)
        .bg(cx.palette.code_bg);
    let done = tool.status == ToolStatus::Done;
    if done && let Some(path) = progress.path.clone() {
        return Some(finished(frame, PathBuf::from(path), width, height, cx));
    }
    if !running && !done {
        return None;
    }
    // While it draws, the picture itself breathes, in step with the other running indicators.
    let breath = widgets::spinner::running_opacity();
    let pulse = 0.62 + 0.38 * breath;
    let Some(preview) = tool.images.last().and_then(images::decoded) else {
        return Some(
            frame
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::from(AppIcon::Image)
                        .large()
                        .text_color(cx.muted.opacity(0.3 + 0.4 * breath)),
                )
                .into_any_element(),
        );
    };
    let layer = |picture: Arc<gpui_kit::Image>, opacity: f32| {
        img(picture)
            .absolute()
            .top_0()
            .left_0()
            .w(px(width))
            .h(px(height))
            .object_fit(ObjectFit::Cover)
            .rounded(px(CORNER))
            .opacity(opacity * pulse)
    };
    let shown = transition::frame(&cx.id, &preview);
    Some(
        frame
            .when_some(shown.from, |this, (from, opacity)| {
                this.child(layer(from, opacity))
            })
            .child(layer(shown.to, shown.opacity))
            .into_any_element(),
    )
}

/// The finished picture: it opens in the viewer, which the pointer and a corner button say.
fn finished(
    frame: Stateful<Div>,
    path: PathBuf,
    width: f32,
    height: f32,
    cx: &CardContext<'_>,
) -> AnyElement {
    const GROUP: &str = "image-card-picture";
    let file = path.clone();
    let hover = cx.palette.accent;
    // In a conversation of a project: a share button beside the corner one.
    let session = cx.session.read(cx.app);
    let share = session
        .project()
        .filter(|_| session.host().is_none())
        .and_then(|project| crate::projects::files::add_label(project, cx.app))
        .map(|label| {
            let shared = path.to_string_lossy().into_owned();
            div()
                .id("image-card-share")
                .role(Role::Button)
                .aria_label(label)
                .p(px(6.))
                .rounded_md()
                .bg(black().opacity(0.45))
                .opacity(0.)
                .group_hover(GROUP, |style| style.opacity(1.))
                .hover(|style| style.bg(black().opacity(0.75)))
                .cursor_pointer()
                .tooltip(move |window, cx| {
                    component::tooltip::Tooltip::new(label).build(window, cx)
                })
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    window.dispatch_action(
                        Box::new(crate::chat::ShareFile {
                            path: shared.clone(),
                        }),
                        cx,
                    );
                })
                .child(Icon::from(AppIcon::Share).small().text_color(white()))
        });
    frame
        .group(GROUP)
        .cursor_pointer()
        .hover(move |style| style.border_color(hover.opacity(0.8)))
        .tooltip(|window, cx| {
            component::tooltip::Tooltip::new(widgets::i18n::t("Open in the viewer"))
                .build(window, cx)
        })
        .on_click(move |_, window, cx| open(&file, window, cx))
        .child(
            img(path)
                .w(px(width))
                .h(px(height))
                .object_fit(ObjectFit::Contain)
                .rounded(px(CORNER)),
        )
        // A faint veil on hover, so the picture reads as something to press.
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .rounded(px(CORNER))
                .bg(black().opacity(0.))
                .group_hover(GROUP, |style| style.bg(black().opacity(0.14))),
        )
        .child(
            h_flex()
                .absolute()
                .top(px(8.))
                .right(px(8.))
                .gap_1p5()
                .children(share)
                .child(
                    div()
                        .p(px(6.))
                        .rounded_md()
                        .bg(black().opacity(0.45))
                        .opacity(0.75)
                        .group_hover(GROUP, |style| style.opacity(1.).bg(black().opacity(0.65)))
                        .child(Icon::from(AppIcon::Maximize).small().text_color(white())),
                ),
        )
        .into_any_element()
}

/// From one step's preview to the next: the new one comes in coarsely pixelated over the old,
/// and its pixels get finer until it is sharp.
mod transition {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::io::Cursor;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use gpui_kit::{ElementId, ImageFormat};

    /// How long a change takes.
    const LENGTH: Duration = Duration::from_millis(900);
    /// Pixels across the longer side at each stage, coarse to fine; then the preview itself.
    const CELLS: [u32; 5] = [6, 12, 24, 48, 96];
    /// The share of the time the old preview takes to fade out.
    const FADE: f32 = 0.35;

    struct Transition {
        from: Option<Arc<gpui_kit::Image>>,
        to: Arc<gpui_kit::Image>,
        /// `to` pixelated, coarse to fine.
        stages: Vec<Arc<gpui_kit::Image>>,
        started: Instant,
    }

    thread_local! {
        static CARDS: RefCell<HashMap<ElementId, Transition>> = RefCell::new(HashMap::new());
    }

    /// What to draw now: the old preview (fading) and the new one at its stage.
    pub struct Shown {
        pub from: Option<(Arc<gpui_kit::Image>, f32)>,
        pub to: Arc<gpui_kit::Image>,
        pub opacity: f32,
    }

    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    pub fn frame(card: &ElementId, preview: &Arc<gpui_kit::Image>) -> Shown {
        CARDS.with(|cards| {
            let mut cards = cards.borrow_mut();
            let fresh = cards
                .get(card)
                .is_none_or(|transition| transition.to.id != preview.id);
            if fresh {
                if cards.len() > 16 {
                    cards.clear();
                }
                let from = cards.remove(card).map(|old| old.to);
                cards.insert(
                    card.clone(),
                    Transition {
                        from,
                        to: preview.clone(),
                        stages: pixelated(preview),
                        started: Instant::now(),
                    },
                );
            }
            let transition = &cards[card];
            let reduce = transition.stages.is_empty();
            let t = (transition.started.elapsed().as_secs_f32() / LENGTH.as_secs_f32()).min(1.);
            let appear = (t / FADE).min(1.);
            let from = transition
                .from
                .clone()
                .filter(|_| appear < 1.)
                .map(|from| (from, 1. - appear));
            // The stages share the time before the end; the sharp preview holds the last part.
            let stage = (t * (CELLS.len() as f32 + 1.)) as usize;
            let to = if reduce || t >= 1. {
                transition.to.clone()
            } else {
                transition
                    .stages
                    .get(stage)
                    .cloned()
                    .unwrap_or_else(|| transition.to.clone())
            };
            Shown {
                from,
                to,
                opacity: if transition.from.is_some() {
                    appear
                } else {
                    1.
                },
            }
        })
    }

    /// `picture` with ever finer square pixels; empty when it can't be read.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )] // pixel counts
    fn pixelated(picture: &gpui_kit::Image) -> Vec<Arc<gpui_kit::Image>> {
        let format = match picture.format {
            ImageFormat::Png => image::ImageFormat::Png,
            _ => return Vec::new(),
        };
        let Ok(decoded) = image::load_from_memory_with_format(&picture.bytes, format) else {
            return Vec::new();
        };
        let (width, height) = (decoded.width().max(1), decoded.height().max(1));
        let longer = width.max(height);
        CELLS
            .iter()
            .filter(|&&cells| cells < longer)
            .filter_map(|&cells| {
                let small = decoded.resize_exact(
                    (width * cells).div_ceil(longer).max(1),
                    (height * cells).div_ceil(longer).max(1),
                    image::imageops::FilterType::Triangle,
                );
                // Blown up without smoothing, back to the preview's proportions, large enough
                // that drawing it keeps the squares.
                let target = 512. / longer as f32;
                let blocks = small.resize_exact(
                    ((width as f32 * target).round() as u32).max(1),
                    ((height as f32 * target).round() as u32).max(1),
                    image::imageops::FilterType::Nearest,
                );
                let mut bytes = Vec::new();
                blocks
                    .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
                    .ok()?;
                Some(Arc::new(gpui_kit::Image::from_bytes(
                    ImageFormat::Png,
                    bytes,
                )))
            })
            .collect()
    }
}

/// Opens the saved picture in the viewer.
pub(crate) fn open(path: &std::path::Path, window: &mut Window, cx: &mut App) {
    let Ok(bytes) = std::fs::read(path) else {
        return;
    };
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    let picture: Arc<[Image]> = Arc::from(vec![Image::new(&data, "image/png")]);
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    images::open_named_viewer(picture, vec![name], 0, window, cx);
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::sync::Arc;

    use gpui_kit::{ElementId, ImageFormat};

    fn png(width: u32, height: u32, shade: u8) -> Arc<gpui_kit::Image> {
        let picture = image::RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([
                u8::try_from(x % 256).unwrap(),
                u8::try_from(y % 256).unwrap(),
                shade,
            ])
        });
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgb8(picture)
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        Arc::new(gpui_kit::Image::from_bytes(ImageFormat::Png, bytes))
    }

    /// A new preview starts coarsely pixelated over the old one, which fades.
    #[test]
    fn previews_come_in_pixelated() {
        let card = ElementId::Name("card".into());
        let first = png(128, 96, 0);
        let shown = super::transition::frame(&card, &first);
        assert!(shown.from.is_none(), "nothing before the first");
        assert_ne!(shown.to.id, first.id, "a pixelated stage, not the preview");
        let size = imagesize::blob_size(&shown.to.bytes).unwrap();
        assert_eq!(
            (size.width, size.height),
            (512, 384),
            "the preview's proportions"
        );

        let second = png(128, 96, 200);
        let shown = super::transition::frame(&card, &second);
        let (from, opacity) = shown.from.expect("the old one fades");
        assert_eq!(from.id, first.id);
        assert!(opacity > 0.9);
        assert!(shown.opacity < 0.1);
    }
}
