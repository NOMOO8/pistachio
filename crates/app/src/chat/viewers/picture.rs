//! The picture viewer: one picture at a time in the full-window viewer dialog, with a bar to
//! browse, zoom, rotate, crop, show it in black and white and save it.
//!
//! The picture is sized and placed here, not by layout: GPUI keeps a picture's proportions in
//! layout, so a box of other proportions would cut it off. Zoom with the bar, ⌘ + / ⌘ − / ⌘ 0,
//! a pinch on the trackpad or ⌘ (or Ctrl) and the scroll wheel; a zoomed picture moves with a
//! drag or two fingers. Edits apply to what is shown and saved, never to the file it came from.

use std::cell::Cell;
use std::io::Cursor;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::button::Button;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use transcript::Image;

use super::dialog::{self, button};
use widgets::theme::palette;
use widgets::{AppIcon, QuietButton as _};

const MIN_SCALE: f32 = 0.05;
const MAX_SCALE: f32 = 8.;
/// The zoom buttons' stops.
const STOPS: [f32; 14] = [
    0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 1., 1.25, 1.5, 2., 3., 4., 6., 8.,
];

/// Opens the viewer on `images[start]`, with the file names Save to… suggests.
pub fn open(
    images: &[Image],
    names: Vec<Option<String>>,
    start: usize,
    window: &mut Window,
    cx: &mut App,
) {
    let pictures = images
        .iter()
        .enumerate()
        .map(|(index, image)| Picture {
            original: crate::chat::conversation::images::decoded(image),
            name: names.get(index).cloned().flatten(),
        })
        .collect();
    let viewer = cx.new(|cx| ImageViewer::new(pictures, start, cx));
    let focus = viewer.read(cx).focus.clone();
    dialog::open(viewer, focus, window, cx);
}

struct Picture {
    original: Option<Arc<gpui_kit::Image>>,
    name: Option<String>,
}

/// The picture on show, with the edits made to it.
struct Shown {
    image: Arc<gpui_kit::Image>,
    /// Its width and height in pixels.
    size: (f32, f32),
    /// Rotated or cropped.
    edited: bool,
}

/// What a drag on the picture does.
#[derive(Clone, Copy)]
enum Drag {
    /// Moves a zoomed picture: where the pointer and the picture were.
    Pan(Point<Pixels>, Point<Pixels>),
    /// Selects what to keep, from this corner (in the canvas).
    Crop(Point<Pixels>),
}

pub struct ImageViewer {
    pictures: Vec<Picture>,
    current: usize,
    shown: Option<Shown>,
    gray: bool,
    /// `None` fits the picture in the view.
    zoom: Option<f32>,
    /// From the middle of the view.
    offset: Point<Pixels>,
    cropping: bool,
    drag: Option<Drag>,
    /// The crop being selected, in the canvas.
    selection: Option<Bounds<Pixels>>,
    /// The canvas, as last drawn (in the window).
    canvas: Rc<Cell<Bounds<Pixels>>>,
    focus: FocusHandle,
    /// What the last save did.
    note: Option<Result<String, String>>,
}

impl ImageViewer {
    fn new(pictures: Vec<Picture>, start: usize, cx: &mut Context<Self>) -> Self {
        let mut viewer = Self {
            current: start.min(pictures.len().saturating_sub(1)),
            pictures,
            shown: None,
            gray: false,
            zoom: None,
            offset: Point::default(),
            cropping: false,
            drag: None,
            selection: None,
            canvas: Rc::new(Cell::new(Bounds::default())),
            focus: cx.focus_handle(),
            note: None,
        };
        viewer.show(viewer.current);
        viewer
    }

    /// Shows picture `index` as it is, fitted.
    fn show(&mut self, index: usize) {
        self.current = index;
        self.shown = self
            .pictures
            .get(index)
            .and_then(|picture| picture.original.clone())
            .map(|image| Shown {
                size: natural_size(&image).unwrap_or((1., 1.)),
                image,
                edited: false,
            });
        self.gray = false;
        self.fit();
        self.cropping = false;
        self.selection = None;
        self.note = None;
    }

    fn fit(&mut self) {
        self.zoom = None;
        self.offset = Point::default();
    }

    fn go(&mut self, step: isize, cx: &mut Context<Self>) {
        let count = self.pictures.len();
        if count < 2 {
            return;
        }
        let next = (self.current.cast_signed() + step).rem_euclid(count.cast_signed());
        self.show(next.unsigned_abs());
        cx.notify();
    }

    /// The scale that shows all of the picture in the view.
    fn fit_scale(&self) -> f32 {
        let view = self.canvas.get().size;
        let Some(shown) = &self.shown else { return 1. };
        if view.width <= px(1.) || view.height <= px(1.) {
            return 1.;
        }
        (view.width.as_f32() / shown.size.0).min(view.height.as_f32() / shown.size.1)
    }

    fn scale(&self) -> f32 {
        self.zoom.unwrap_or_else(|| self.fit_scale())
    }

    /// Where the picture is drawn, in the canvas.
    fn picture_bounds(&self) -> Bounds<Pixels> {
        let view = self.canvas.get().size;
        let Some(shown) = &self.shown else {
            return Bounds::default();
        };
        let scale = self.scale();
        let size = size(px(shown.size.0 * scale), px(shown.size.1 * scale));
        let center = point(view.width / 2., view.height / 2.) + self.offset;
        Bounds::new(center - point(size.width / 2., size.height / 2.), size)
    }

    /// Keeps a picture larger than the view covering it, and a smaller one in the middle.
    fn clamp_offset(&mut self) {
        let view = self.canvas.get().size;
        let shown = self.picture_bounds().size;
        let limit = |picture: Pixels, view: Pixels| ((picture - view) / 2.).max(px(0.));
        let (x, y) = (
            limit(shown.width, view.width),
            limit(shown.height, view.height),
        );
        self.offset = point(self.offset.x.clamp(-x, x), self.offset.y.clamp(-y, y));
    }

    /// Zooms to `scale`, keeping what is at `at` (in the window) where it is.
    fn zoom_to(&mut self, scale: f32, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let canvas = self.canvas.get();
        let old = self.scale();
        let new = scale.clamp(MIN_SCALE, MAX_SCALE);
        let anchor = at.map_or(
            point(canvas.size.width / 2., canvas.size.height / 2.),
            |at| at - canvas.origin,
        );
        let center = point(canvas.size.width / 2., canvas.size.height / 2.) + self.offset;
        let from_center = anchor - center;
        self.offset += from_center * (1. - new / old);
        self.zoom = Some(new);
        self.clamp_offset();
        cx.notify();
    }

    fn zoom_step(&mut self, zoom_in: bool, cx: &mut Context<Self>) {
        let scale = self.scale();
        let next = if zoom_in {
            STOPS.into_iter().find(|stop| *stop > scale * 1.01)
        } else {
            STOPS.into_iter().rev().find(|stop| *stop < scale * 0.99)
        };
        if let Some(next) = next {
            self.zoom_to(next, None, cx);
        }
    }

    fn fit_or_actual(&mut self, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if self.zoom.is_some() {
            self.fit();
            cx.notify();
        } else {
            self.zoom_to(1., at, cx);
        }
    }

    /// The picture on show as pixels, with the edits so far.
    fn pixels(&self) -> Option<image::DynamicImage> {
        image::load_from_memory(&self.shown.as_ref()?.image.bytes).ok()
    }

    /// Replaces the picture on show with `pixels`.
    fn replace(&mut self, pixels: &image::DynamicImage) {
        let mut bytes = Vec::new();
        if pixels
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .is_err()
        {
            return;
        }
        #[allow(clippy::cast_precision_loss)] // pixel counts
        let size = (pixels.width() as f32, pixels.height() as f32);
        self.shown = Some(Shown {
            image: Arc::new(gpui_kit::Image::from_bytes(ImageFormat::Png, bytes)),
            size,
            edited: true,
        });
        self.fit();
        self.note = None;
    }

    fn rotate(&mut self, clockwise: bool, cx: &mut Context<Self>) {
        if let Some(pixels) = self.pixels() {
            let turned = if clockwise {
                pixels.rotate90()
            } else {
                pixels.rotate270()
            };
            self.replace(&turned);
            cx.notify();
        }
    }

    /// Crops to `selection` (in the canvas).
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )] // pixel counts
    fn crop(&mut self, selection: Bounds<Pixels>, cx: &mut Context<Self>) {
        let picture = self.picture_bounds();
        let kept = selection.intersect(&picture);
        if kept.size.width <= px(4.) || kept.size.height <= px(4.) {
            return;
        }
        let Some(pixels) = self.pixels() else { return };
        let scale = self.scale();
        let x = ((kept.origin.x - picture.origin.x).as_f32() / scale).round() as u32;
        let y = ((kept.origin.y - picture.origin.y).as_f32() / scale).round() as u32;
        let width = (kept.size.width.as_f32() / scale).round().max(1.) as u32;
        let height = (kept.size.height.as_f32() / scale).round().max(1.) as u32;
        let cropped = pixels.crop_imm(
            x.min(pixels.width() - 1),
            y.min(pixels.height() - 1),
            width.min(pixels.width() - x.min(pixels.width() - 1)),
            height.min(pixels.height() - y.min(pixels.height() - 1)),
        );
        self.replace(&cropped);
        cx.notify();
    }

    /// Back to the picture as it came.
    fn undo(&mut self, cx: &mut Context<Self>) {
        self.show(self.current);
        cx.notify();
    }

    /// Asks where to save the picture as shown, and writes it there.
    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(shown) = &self.shown else { return };
        let untouched = !shown.edited && !self.gray;
        let original = self
            .pictures
            .get(self.current)
            .and_then(|picture| picture.original.clone());
        let extension = if untouched {
            original
                .as_ref()
                .map_or("png", |image| extension(image.format))
        } else {
            "png"
        };
        let stem = self
            .pictures
            .get(self.current)
            .and_then(|picture| picture.name.clone())
            .map_or_else(
                || widgets::i18n::t("Picture"),
                |name| {
                    std::path::Path::new(&name)
                        .file_stem()
                        .map_or(name.clone(), |stem| stem.to_string_lossy().into_owned())
                },
            );
        let name = if untouched {
            format!("{stem}.{extension}")
        } else {
            format!("{stem} edited.{extension}")
        };
        let bytes = if untouched {
            original.map(|image| image.bytes.clone())
        } else {
            self.pixels().and_then(|pixels| {
                let pixels = if self.gray {
                    pixels.grayscale()
                } else {
                    pixels
                };
                let mut bytes = Vec::new();
                pixels
                    .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
                    .ok()
                    .map(|()| bytes)
            })
        };
        let Some(bytes) = bytes else {
            self.note = Some(Err(widgets::i18n::t("This picture can't be saved.")));
            cx.notify();
            return;
        };
        let folder = dirs::picture_dir()
            .or_else(dirs::download_dir)
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let chosen = cx.prompt_for_new_path(&folder, Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let written = std::fs::write(&path, &bytes)
                .map(|()| path.display().to_string())
                .map_err(|error| widgets::i18n::tf("Could not save it: {}", &[&error.to_string()]));
            let _ = this.update(cx, |this, cx| {
                this.note = Some(written);
                cx.notify();
            });
        })
        .detach();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.modifiers.alt || key.modifiers.control {
            return;
        }
        match key.key.as_str() {
            "left" => self.go(-1, cx),
            "right" => self.go(1, cx),
            "=" | "+" => self.zoom_step(true, cx),
            "-" => self.zoom_step(false, cx),
            "0" => {
                self.fit();
                cx.notify();
            }
            "1" if !key.modifiers.secondary(cx) => self.zoom_to(1., None, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(20.));
        if event.modifiers.platform || event.modifiers.control {
            // ⌘ or Ctrl with the wheel zooms where the pointer is.
            let factor = (-delta.y.as_f32() / 240.).exp();
            self.zoom_to(self.scale() * factor, Some(event.position), cx);
        } else if self.zoom.is_some() {
            self.offset += delta;
            self.clamp_offset();
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let at = event.position - self.canvas.get().origin;
        if self.cropping {
            self.drag = Some(Drag::Crop(at));
            self.selection = Some(Bounds::new(at, Size::default()));
        } else if event.click_count == 2 {
            self.fit_or_actual(Some(event.position), cx);
        } else if self.zoom.is_some() {
            self.drag = Some(Drag::Pan(event.position, self.offset));
        }
        cx.notify();
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        match self.drag {
            Some(Drag::Pan(from, offset)) => {
                self.offset = offset + (event.position - from);
                self.clamp_offset();
            }
            Some(Drag::Crop(from)) => {
                let to = event.position - self.canvas.get().origin;
                self.selection = Some(Bounds::from_corners(
                    point(from.x.min(to.x), from.y.min(to.y)),
                    point(from.x.max(to.x), from.y.max(to.y)),
                ));
            }
            None => return,
        }
        cx.notify();
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(Drag::Crop(_)) = self.drag.take()
            && let Some(selection) = self.selection.take()
        {
            self.cropping = false;
            self.crop(selection, cx);
        }
        cx.notify();
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let border = theme.border;
        let count = self.pictures.len();
        let scale = self.scale();
        let editable = self.shown.is_some();
        let changed = self.shown.as_ref().is_some_and(|shown| shown.edited) || self.gray;
        let name = self
            .pictures
            .get(self.current)
            .and_then(|picture| picture.name.clone())
            .unwrap_or_else(|| widgets::i18n::t("Picture"));
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // pixel counts
        let dimensions = self
            .shown
            .as_ref()
            .map(|shown| format!("{} × {}", shown.size.0 as u32, shown.size.1 as u32));
        let separator = || div().flex_none().mx_1().w(px(1.)).h(px(18.)).bg(border);
        dialog::toolbar(cx)
            .when(count > 1, |this| {
                this.child(
                    button(
                        "image-previous",
                        IconName::ChevronLeft,
                        "Previous picture",
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.go(-1, cx))),
                )
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(muted)
                        .child(format!("{} / {count}", self.current + 1)),
                )
                .child(
                    button("image-next", IconName::ChevronRight, "Next picture", cx)
                        .on_click(cx.listener(|this, _, _, cx| this.go(1, cx))),
                )
                .child(separator())
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(div().min_w_0().truncate().text_sm().child(name))
                    .when_some(dimensions, |this, dimensions| {
                        this.child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(muted)
                                .child(dimensions),
                        )
                    }),
            )
            .child(
                button("image-zoom-out", IconName::Minus, "Zoom out (⌘ −)", cx)
                    .disabled(!editable || scale <= STOPS[0])
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_step(false, cx))),
            )
            .child(
                Button::new("image-fit")
                    .quiet(cx)
                    .small()
                    .w(px(56.))
                    .label(format!("{:.0}%", scale * 100.))
                    .tooltip(widgets::i18n::t("Fit in the window (⌘ 0)"))
                    .disabled(!editable)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.fit();
                        cx.notify();
                    })),
            )
            .child(
                button("image-zoom-in", IconName::Plus, "Zoom in (⌘ +)", cx)
                    .disabled(!editable || scale >= MAX_SCALE)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_step(true, cx))),
            )
            .child(
                Button::new("image-actual")
                    .quiet(cx)
                    .small()
                    .label("1:1")
                    .tooltip(widgets::i18n::t("Actual size (1)"))
                    .disabled(!editable)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_to(1., None, cx))),
            )
            .child(separator())
            .child(
                button("image-rotate-left", AppIcon::RotateCcw, "Rotate left", cx)
                    .disabled(!editable)
                    .on_click(cx.listener(|this, _, _, cx| this.rotate(false, cx))),
            )
            .child(
                button("image-rotate-right", IconName::RotateCw, "Rotate right", cx)
                    .disabled(!editable)
                    .on_click(cx.listener(|this, _, _, cx| this.rotate(true, cx))),
            )
            .child(
                button(
                    "image-crop",
                    AppIcon::Crop,
                    "Crop: drag over the part to keep",
                    cx,
                )
                .selected(self.cropping)
                .disabled(!editable)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.cropping = !this.cropping;
                    this.selection = None;
                    cx.notify();
                })),
            )
            .child(
                button("image-gray", AppIcon::Contrast, "Black and white", cx)
                    .selected(self.gray)
                    .disabled(!editable)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.gray = !this.gray;
                        this.note = None;
                        cx.notify();
                    })),
            )
            .child(
                button("image-undo", IconName::Undo2, "Undo the changes", cx)
                    .disabled(!changed)
                    .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
            )
            .child(separator())
            .child(
                Button::new("image-save")
                    .small()
                    .outline()
                    .icon(AppIcon::Download)
                    .label(widgets::i18n::t("Save to…"))
                    .tooltip(if changed {
                        widgets::i18n::t("Save the picture as shown")
                    } else {
                        widgets::i18n::t("Save a copy of the picture")
                    })
                    .disabled(!editable)
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            )
            .child(div().w(px(4.)))
            .child(dialog::close(cx))
    }

    fn render_canvas(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let accent = palette(cx).accent;
        let canvas_bounds = self.canvas.clone();
        let picture = self.picture_bounds();
        let movable = self.zoom.is_some()
            && (picture.size.width > self.canvas.get().size.width
                || picture.size.height > self.canvas.get().size.height);
        div()
            .id("image-canvas")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(palette(cx).code_bg)
            .when(self.cropping, |this| this.cursor_crosshair())
            .when(!self.cropping && movable, |this| {
                this.cursor(if self.drag.is_some() {
                    CursorStyle::ClosedHand
                } else {
                    CursorStyle::OpenHand
                })
            })
            .on_scroll(cx.listener(Self::on_scroll))
            .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                this.zoom_to(this.scale() * (1. + event.delta), Some(event.position), cx);
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            // Where the canvas is, for the pointer and the fitted size.
            .child(
                canvas(
                    move |bounds, _, _| {
                        let changed = canvas_bounds.get() != bounds;
                        canvas_bounds.set(bounds);
                        changed
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(match &self.shown {
                Some(shown) => img(shown.image.clone())
                    .absolute()
                    .left(picture.origin.x)
                    .top(picture.origin.y)
                    .w(picture.size.width)
                    .h(picture.size.height)
                    .grayscale(self.gray)
                    .into_any_element(),
                None => div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_sm()
                    .text_color(muted)
                    .child(widgets::i18n::t("This picture can't be shown"))
                    .into_any_element(),
            })
            .when_some(self.selection, |this, selection| {
                this.child(
                    div()
                        .absolute()
                        .left(selection.origin.x)
                        .top(selection.origin.y)
                        .w(selection.size.width)
                        .h(selection.size.height)
                        .border_1()
                        .border_color(accent)
                        .bg(accent.opacity(0.12)),
                )
            })
            .when(self.cropping && self.selection.is_none(), |this| {
                this.child(hint(
                    &widgets::i18n::t("Drag over the part of the picture to keep"),
                    cx,
                ))
            })
            .when_some(self.note.clone(), |this, note| {
                this.child(hint(
                    &match note {
                        Ok(path) => widgets::i18n::tf("Saved to {}", &[&path]),
                        Err(error) => error,
                    },
                    cx,
                ))
            })
    }
}

/// A line at the bottom of the canvas.
fn hint(text: &str, cx: &App) -> Div {
    div()
        .absolute()
        .bottom(px(16.))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(
            div()
                .px_3()
                .py_1p5()
                .rounded_lg()
                .bg(black().opacity(0.65))
                .text_xs()
                .text_color(white())
                .child(text.to_owned()),
        )
        .text_color(cx.theme().foreground)
}

impl Render for ImageViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let area = dialog::area(window, cx);
        // Before the canvas has been drawn once, fit to what it will be.
        if self.canvas.get().size.width <= px(1.) {
            self.canvas.set(Bounds::new(
                Point::default(),
                size(area.width, area.height - px(dialog::TOOLBAR)),
            ));
        }
        v_flex_full(area)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .child(self.render_toolbar(cx))
            .child(self.render_canvas(cx))
    }
}

fn v_flex_full(area: Size<Pixels>) -> Div {
    v_flex().w(area.width).h(area.height)
}

/// A file extension for pictures of `format`.
fn extension(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Webp => "webp",
        ImageFormat::Gif => "gif",
        ImageFormat::Svg => "svg",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Tiff => "tiff",
        _ => "png",
    }
}

/// A picture's width and height in pixels, from its header.
#[allow(clippy::cast_precision_loss)] // pixel counts
fn natural_size(picture: &gpui_kit::Image) -> Option<(f32, f32)> {
    let size = imagesize::blob_size(&picture.bytes).ok()?;
    Some((size.width as f32, size.height as f32))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::sync::Arc;

    use gpui_kit::{AppContext as _, Bounds, ImageFormat, TestAppContext, point, px, size};

    use super::{ImageViewer, Picture};

    fn png(width: u32, height: u32) -> Arc<gpui_kit::Image> {
        let picture = image::RgbImage::from_pixel(width, height, image::Rgb([200, 30, 30]));
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgb8(picture)
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        Arc::new(gpui_kit::Image::from_bytes(ImageFormat::Png, bytes))
    }

    fn viewer(cx: &mut TestAppContext) -> gpui_kit::Entity<ImageViewer> {
        cx.update(|cx| {
            cx.new(|cx| {
                let viewer = ImageViewer::new(
                    vec![
                        Picture {
                            original: Some(png(400, 200)),
                            name: Some("wide.png".into()),
                        },
                        Picture {
                            original: Some(png(100, 300)),
                            name: None,
                        },
                    ],
                    0,
                    cx,
                );
                viewer
                    .canvas
                    .set(Bounds::new(point(px(0.), px(0.)), size(px(800.), px(800.))));
                viewer
            })
        })
    }

    #[gpui_kit::test]
    fn fits_then_zooms_where_the_pointer_is(cx: &mut TestAppContext) {
        let viewer = viewer(cx);
        viewer.update(cx, |viewer, cx| {
            assert!((viewer.scale() - 2.).abs() < 1e-4, "fitted to the width");
            let picture = viewer.picture_bounds();
            assert_eq!(picture.size, size(px(800.), px(400.)));
            assert_eq!(picture.origin, point(px(0.), px(200.)));
            // What is under the pointer stays there.
            let at = point(px(600.), px(400.));
            let before = (at.x - picture.origin.x) / picture.size.width;
            viewer.zoom_to(4., Some(at), cx);
            let after = viewer.picture_bounds();
            let now = (at.x - after.origin.x) / after.size.width;
            assert!((before - now).abs() < 1e-3, "{before} {now}");
            viewer.zoom_step(true, cx);
            assert!((viewer.scale() - 6.).abs() < 1e-4);
            viewer.fit();
            assert!((viewer.scale() - 2.).abs() < 1e-4);
        });
    }

    #[gpui_kit::test]
    fn rotates_crops_and_undoes(cx: &mut TestAppContext) {
        let viewer = viewer(cx);
        viewer.update(cx, |viewer, cx| {
            viewer.rotate(true, cx);
            assert_eq!(viewer.shown.as_ref().unwrap().size, (200., 400.));
            // Fitted at 2×: the left half of the picture, on screen.
            let picture = viewer.picture_bounds();
            let half = Bounds::new(
                picture.origin,
                size(picture.size.width / 2., picture.size.height),
            );
            viewer.crop(half, cx);
            assert_eq!(viewer.shown.as_ref().unwrap().size, (100., 400.));
            viewer.undo(cx);
            let shown = viewer.shown.as_ref().unwrap();
            assert_eq!(shown.size, (400., 200.));
            assert!(!shown.edited);
        });
    }

    #[gpui_kit::test]
    fn browses_and_starts_fitted(cx: &mut TestAppContext) {
        let viewer = viewer(cx);
        viewer.update(cx, |viewer, cx| {
            viewer.zoom_to(3., None, cx);
            viewer.gray = true;
            viewer.go(1, cx);
            assert_eq!(viewer.current, 1);
            assert!(viewer.zoom.is_none() && !viewer.gray);
            viewer.go(1, cx);
            assert_eq!(viewer.current, 0, "round again");
        });
    }
}
