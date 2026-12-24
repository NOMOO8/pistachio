//! Settings → Image generation, the dialog that offers a model when the tool is turned on without
//! one, the download's details and its notifications.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::setting::{SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use image_gen::catalog::{ImageModel, MODELS, ModelFile, Role};
use image_gen::engine::EngineBuild;
use image_gen::fit::Fit;

use super::{Engine, Imaging, Look, imaging};
use crate::app::settings::AppSettings;
use crate::models::store::StoreEvent;
use crate::ui::download::size_label;
use crate::ui::download::{self, Details, Part, download_button, download_label};
use widgets::dialog::open_form_dialog;
use widgets::theme::palette;
use widgets::{AppIcon, QuietButton as _};

pub fn page() -> SettingPage {
    SettingPage::new(widgets::i18n::t("Image generation"))
        .icon(AppIcon::Image)
        .topics([
            "photo",
            "draw",
            "drawing",
            "art",
            "artwork",
            "paint",
            "painting",
            "illustration",
            "graphics",
            "design",
            "logo",
            "picture",
            "sketch",
            "poster",
            "avatar",
            "icon",
            "cartoon",
            "portrait",
            "wallpaper",
            "Midjourney",
            "DALL-E",
            "render",
        ])
        .description(widgets::i18n::t(
            "Pictures made on this computer by the generate_image tool. Nothing comes with the \
             app: download a model below, then turn the tool on in Settings → Tools, for chats, \
             Code sessions or both. Pictures never leave this computer.",
        ))
        .group(
            SettingGroup::new()
                .title(widgets::i18n::t("This computer"))
                .about(widgets::i18n::t(
                    "What pictures are made with here: the graphics processor and the engine.",
                ))
                .topics([
                    "hardware",
                    "Nvidia",
                    "AMD",
                    "graphics card",
                    "memory",
                    "VRAM",
                    "speed",
                    "video card",
                    "Radeon",
                    "RTX",
                    "Apple Silicon",
                    "CPU",
                    "acceleration",
                    "out of memory",
                    "chip",
                ])
                .item(
                    SettingItem::render(|_, _, cx| computer_line(cx))
                        .keywords(["engine", "graphics", "GPU", "Metal", "CUDA", "Vulkan"]),
                ),
        )
        .group(
            SettingGroup::new()
                .title(widgets::i18n::t("Models"))
                .about(widgets::i18n::t(
                    "The image models that run on this computer: download, choose or remove one.",
                ))
                .topics([
                    "photo",
                    "drawing",
                    "art",
                    "offline",
                    "storage",
                    "diffusion",
                    "checkpoint",
                    "weights",
                    "LoRA",
                    "download",
                    "picture model",
                ])
                .item(
                    SettingItem::render(|_, _, cx| {
                        crate::app::online::refresh(cx);
                        model_rows(cx)
                    })
                    .keywords([
                        "image",
                        "picture",
                        "SD-Turbo",
                        "FLUX",
                        "Z-Image",
                        "stable diffusion",
                    ]),
                ),
        )
}

/// What this computer runs the engine on, or why it can't, and how the engine is doing.
fn computer_line(cx: &App) -> AnyElement {
    let Some(imaging) = super::try_imaging(cx) else {
        return div().into_any_element();
    };
    let imaging = imaging.read(cx);
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let text = |text: String, color: Hsla| div().text_sm().text_color(color).child(text);
    let first = if let Some(why) = imaging.unavailable() {
        text(why.to_owned(), palette(cx).warning)
    } else if let Some(build) = imaging.build() {
        let engine = if imaging.engine_installed(cx) {
            widgets::i18n::t("downloaded")
        } else {
            widgets::i18n::tf("{} to download", &[&size_label(build.size())])
        };
        text(
            widgets::i18n::tf(
                "Pictures are made on {}. The engine is stable-diffusion.cpp (MIT), {} \
                 with the first model.",
                &[&build.runs_on, &engine.as_str()],
            ),
            muted,
        )
    } else {
        text(widgets::i18n::t("Looking at this computer…"), muted)
    };
    let model_name = |id: &str| image_gen::catalog::model(id).map_or(id.to_owned(), |m| m.label());
    let state: Option<AnyElement> = match &imaging.engine {
        Engine::Off if imaging.any_ready(cx) && !imaging.tool_on(cx) => Some(
            text(
                widgets::i18n::t(
                    "The tool is off: turn generate_image on in Settings → Tools.",
                ),
                muted,
            )
            .into_any_element(),
        ),
        Engine::Off => None,
        Engine::Starting(id) => Some(
            text(
                widgets::i18n::tf(
                    "Starting the engine with {}…",
                    &[&model_name(id).as_str()],
                ),
                muted,
            )
            .into_any_element(),
        ),
        Engine::Running(server) => Some(
            text(
                widgets::i18n::tf(
                    "Ready: {} makes the pictures.",
                    &[&model_name(server.model).as_str()],
                ),
                palette(cx).success,
            )
            .into_any_element(),
        ),
        Engine::Failed(id, error) => Some(
            v_flex()
                .gap_1()
                .child(text(
                    widgets::i18n::tf(
                        "The engine did not start with {}.",
                        &[&model_name(id).as_str()],
                    ),
                    palette(cx).error,
                ))
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .font_family(cx.theme().mono_font_family.clone())
                        .child(error.lines().take(6).collect::<Vec<_>>().join("\n")),
                )
                .child(
                    Button::new("image-engine-retry")
                        .label(widgets::i18n::t("Try again"))
                        .outline()
                        .xsmall()
                        .on_click(|_, _, cx| {
                            super::imaging(cx).update(cx, |imaging, cx| imaging.retry(cx));
                        }),
                )
                .into_any_element(),
        ),
    };
    v_flex()
        .w_full()
        .gap_1()
        .child(first)
        .children(state)
        .child(div().pt_2().child(scan_block(imaging, cx)))
        .into_any_element()
}

/// The hardware scan, as in Add models → This device → Deploy a new model: what it is for and a
/// button that pulses until it is pressed, then the scan's bar, then what it found.
fn scan_block(imaging: &Imaging, cx: &App) -> AnyElement {
    let accent = palette(cx).accent_icon;
    let found = imaging.hardware().filter(|_| imaging.shows_fit(cx));
    let scan_button = Button::new("image-scan-hardware")
        .icon(Icon::new(IconName::Cpu).text_color(accent))
        .label(if found.is_some() {
            widgets::i18n::t("Scan again")
        } else {
            widgets::i18n::t("Scan local hardware")
        })
        .when(found.is_some(), |button| button.outline().xsmall())
        .when(found.is_none(), |button| button.form_other(cx))
        .on_click(|_, _, cx| {
            super::imaging(cx).update(cx, |imaging, cx| imaging.look_now(cx));
        });
    match (imaging.look, found) {
        (Look::Scanning { since, found }, _) => {
            crate::ui::hardware::render_scanning(since, found, cx)
        }
        (_, Some(hardware)) => v_flex()
            .w_full()
            .gap_1p5()
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(widgets::i18n::t("Found on this computer")),
                    )
                    .child(scan_button),
            )
            .child(crate::ui::hardware::render_facts(&hardware.facts(), cx))
            .into_any_element(),
        (_, None) => v_flex()
            .w_full()
            .gap_3()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(widgets::i18n::t(
                        "Pistachio looks at this computer's processor, memory, graphics and free \
                         disk to show which models run well here. Nothing leaves this computer.",
                    )),
            )
            .child(
                h_flex().w_full().justify_center().child(
                    // A ring that pulses around the button until it is pressed once.
                    div()
                        .p(px(2.))
                        .rounded(px(10.))
                        .border_2()
                        .border_color(accent)
                        .child(scan_button)
                        .with_animation(
                            "image-scan-pulse",
                            Animation::new(std::time::Duration::from_millis(1400))
                                .repeat()
                                .with_easing(pulsating_between(0.1, 0.9)),
                            move |this, delta| this.border_color(accent.opacity(delta)),
                        ),
                ),
            )
            .into_any_element(),
    }
}

/// A note on how `model` fits this computer.
fn fit_note(imaging: &Imaging, model: &ImageModel, cx: &App) -> Option<(&'static str, bool)> {
    // Shown once the user scanned this computer on the page.
    if !imaging.shows_fit(cx) {
        return None;
    }
    match imaging.fit(model)? {
        Fit::Good if imaging.suggested().id == model.id => Some(("Suggested", true)),
        Fit::Good => None,
        Fit::Slow => Some(("Slow here: no graphics fast enough", false)),
        Fit::TooBig => Some(("Too large for this computer", false)),
    }
}

/// Tier and name, then size · license, then the note; with how it fits.
fn summary(model: &'static ImageModel, imaging: &Imaging, cx: &App) -> Div {
    let theme = cx.theme();
    let accent = palette(cx).accent;
    let fit = fit_note(imaging, model, cx);
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_0p5()
        .child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child(model.label()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(model.maker),
                )
                .when_some(fit, |this, (note, good)| {
                    let color = if good { accent } else { palette(cx).warning };
                    this.child(
                        div()
                            .text_xs()
                            .px_1p5()
                            .rounded_md()
                            .bg(color.opacity(0.15))
                            .text_color(color)
                            .child(note),
                    )
                }),
        )
        .child(div().text_xs().text_color(theme.foreground).child(format!(
            "{} · {} {} · {}",
            size_label(model.size()),
            model.recipe.steps,
            if model.recipe.steps == 1 {
                widgets::i18n::t("step")
            } else {
                widgets::i18n::t("steps")
            },
            model.license
        )))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(model.note),
        )
}

/// The models, each with its state and what can be done with it.
fn model_rows(cx: &App) -> AnyElement {
    let Some(handle) = super::try_imaging(cx) else {
        return div().into_any_element();
    };
    let imaging = handle.read(cx);
    let downloading = imaging
        .models
        .read(cx)
        .download()
        .map(|download| download.model.id);
    let active = imaging.active_model(cx).map(|model| model.id);
    let unavailable = imaging.unavailable().is_some();
    let rows: Vec<AnyElement> = MODELS
        .iter()
        .filter(|model| !model.retired || imaging.model_installed(model, cx))
        .map(|model| {
            let installed = imaging.model_installed(model, cx);
            let progress = imaging.progress(model, cx);
            let actions: AnyElement = if downloading == Some(model.id) {
                // The × beside the bar cancels it.
                div().into_any_element()
            } else if installed {
                h_flex()
                    .gap_2()
                    .child(if active == Some(model.id) {
                        div()
                            .text_xs()
                            .text_color(palette(cx).accent)
                            .child(widgets::i18n::t("In use"))
                            .into_any_element()
                    } else {
                        Button::new(SharedString::from(format!("image-use-{}", model.id)))
                            .label(widgets::i18n::t("Use"))
                            .outline()
                            .xsmall()
                            .on_click(move |_, _, cx| {
                                AppSettings::update(cx, |settings| {
                                    model.id.clone_into(&mut settings.image_model);
                                });
                            })
                            .into_any_element()
                    })
                    .child(
                        Button::new(SharedString::from(format!("image-remove-{}", model.id)))
                            .label(widgets::i18n::t("Remove"))
                            .ghost()
                            .xsmall()
                            .on_click(move |_, _, cx| {
                                super::imaging(cx)
                                    .update(cx, |imaging, cx| imaging.remove(model, cx));
                            }),
                    )
                    .into_any_element()
            } else {
                download_button(
                    format!("image-get-{}", model.id),
                    model.name,
                    download_size(model, imaging, cx),
                    cx,
                )
                .disabled(downloading.is_some() || unavailable || imaging.build().is_none())
                .on_click(move |_, window, cx| ask_to_download(model, window, cx))
                .into_any_element()
            };
            h_flex()
                .w_full()
                .gap_3()
                .py_2()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .child(summary(model, imaging, cx))
                        .when_some(progress, |this, (done, total)| {
                            this.child(download::transfer(
                                &format!("image-{}", model.id),
                                widgets::i18n::t("Downloading"),
                                done,
                                total,
                                Some(Rc::new(|_, cx| {
                                    super::imaging(cx).update(cx, |imaging, cx| imaging.cancel(cx));
                                })),
                                cx,
                            ))
                        }),
                )
                .child(div().flex_none().child(actions))
                .into_any_element()
        })
        .collect();
    v_flex().w_full().children(rows).into_any_element()
}

/// The engine build still to download, if any.
fn missing_engine(imaging: &Imaging, cx: &App) -> Option<&'static EngineBuild> {
    imaging
        .build()
        .filter(|build| !imaging.engines.read(cx).is_installed(build.id))
}

/// What downloading `model` takes now: with the engine when it is missing.
pub fn download_size(model: &ImageModel, imaging: &Imaging, cx: &App) -> u64 {
    model.size() + missing_engine(imaging, cx).map_or(0, EngineBuild::size)
}

/// Asks whether to download `model`, showing every file that comes.
pub fn ask_to_download(model: &'static ImageModel, window: &mut Window, cx: &mut App) {
    let details = {
        let imaging = imaging(cx);
        details(model, missing_engine(imaging.read(cx), cx))
    };
    download::ask_to_download(
        &model.label(),
        details,
        move |cx| imaging(cx).update(cx, |imaging, cx| imaging.download(model, cx)),
        window,
        cx,
    );
}

fn details(model: &'static ImageModel, engine: Option<&'static EngineBuild>) -> Details {
    let mut parts: Vec<Part> = model.files.iter().map(part).collect();
    if let Some(build) = engine {
        parts.extend(build.archives.iter().map(|archive| Part {
            icon: AppIcon::Zap.into(),
            name: if archive.name.starts_with("cudart") {
                widgets::i18n::t("NVIDIA CUDA runtime")
            } else {
                widgets::i18n::t("Image engine (stable-diffusion.cpp)")
            },
            note: widgets::i18n::tf(
                "Runs the model on {} · {}",
                &[&build.runs_on, &archive.name],
            ),
            size: archive.size,
            link: Some("https://github.com/leejet/stable-diffusion.cpp".into()),
        }));
    }
    let size = model.size() + engine.map_or(0, EngineBuild::size);
    // The engine's archives stay, and are unpacked beside them.
    let disk_size = size + engine.map_or(0, |build| build.size() * 2);
    let from_engine = engine.is_some();
    let engine_credit = widgets::i18n::t("and the engine (MIT) ");
    Details {
        on: None,
        intro: widgets::i18n::tf(
            "{} by {}: {} Pictures are made on this computer and never sent anywhere.",
            &[&model.label().as_str(), &model.maker, &model.note],
        ),
        parts,
        size,
        disk_size,
        note: widgets::i18n::tf(
            "The model comes from Hugging Face, {}from its GitHub releases; every file is \
             pinned and checked. It goes into Pistachio's own folder, and you can remove it \
             at any time. License: {}.",
            &[
                if from_engine {
                    engine_credit.as_str()
                } else {
                    ""
                },
                &model.license,
            ],
        ),
    }
}

/// What a file of a model is for.
fn part(file: &'static ModelFile) -> Part {
    let (icon, name, what): (Icon, String, String) = match file.role {
        Role::Checkpoint => (
            AppIcon::Image.into(),
            widgets::i18n::t("Image model"),
            widgets::i18n::t("Draws the picture, reads the prompt and decodes it"),
        ),
        Role::Diffusion => (
            AppIcon::Image.into(),
            widgets::i18n::t("Image model"),
            widgets::i18n::t("Draws the picture"),
        ),
        Role::TextEncoder => (
            AppIcon::Brain.into(),
            widgets::i18n::t("Text encoder"),
            widgets::i18n::t("Reads the prompt"),
        ),
        Role::Vae => (
            AppIcon::Sparkles.into(),
            widgets::i18n::t("Decoder"),
            widgets::i18n::t("Turns the drawing into pixels"),
        ),
        Role::Taesd => (
            AppIcon::Zap.into(),
            widgets::i18n::t("Tiny decoder"),
            widgets::i18n::t("Fast previews and decoding"),
        ),
    };
    Part {
        icon,
        name,
        note: widgets::i18n::tf("{} · {}", &[&what.as_str(), &file.name]),
        size: file.size,
        link: Some(format!("https://huggingface.co/{}", file.repo)),
    }
}

/// Turning the tool on without a model: offers the four, the one suggested for this computer
/// chosen.
pub fn offer_models(window: &mut Window, cx: &mut App) {
    let selected = imaging(cx).read(cx).suggested();
    let dialog = cx.new(|_| OfferDialog { selected });
    open_form_dialog(None, window, cx, move |dialog_view, _, _| {
        dialog_view
            .title(widgets::i18n::t("No image model yet"))
            .w(px(600.))
            .child(dialog.clone())
    });
}

struct OfferDialog {
    selected: &'static ImageModel,
}

impl Render for OfferDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::app::online::refresh(cx);
        let handle = imaging(cx);
        let imaging = handle.read(cx);
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let accent = palette(cx).accent;
        let unavailable = imaging.unavailable().map(str::to_owned);
        let cards: Vec<AnyElement> = MODELS
            .iter()
            .filter(|model| !model.retired)
            .map(|model| {
                let selected = model.id == self.selected.id;
                h_flex()
                    .id(SharedString::from(format!("image-offer-{}", model.id)))
                    .w_full()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(if selected { accent } else { border })
                    .when(selected, |this| this.bg(accent.opacity(0.08)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = model;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex_none()
                            .size(px(14.))
                            .rounded_full()
                            .border_1()
                            .border_color(if selected { accent } else { muted })
                            .when(selected, |this| {
                                this.child(div().m(px(3.)).size(px(6.)).rounded_full().bg(accent))
                            }),
                    )
                    .child(summary(model, imaging, cx))
                    .into_any_element()
            })
            .collect();
        let selected = self.selected;
        let size = download_size(selected, imaging, cx);
        v_flex()
            .gap_3()
            .child(div().text_sm().text_color(muted).child(
                widgets::i18n::t(
                    "generate_image needs an image model on this computer. Pistachio suggests \
                     the one below for it; the larger ones make better pictures but need more \
                     memory and time. You can change or remove it later in Settings → Image \
                     generation.",
                ),
            ))
            .when_some(unavailable.clone(), |this, why| {
                this.child(div().text_sm().text_color(palette(cx).warning).child(why))
            })
            .child(v_flex().gap_2().children(cards))
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .pt_1()
                    .child(
                        Button::new("image-offer-cancel")
                            .label(widgets::i18n::t("Not now"))
                            .ghost()
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        download::offline_aware(
                            Button::new("image-offer-download")
                                .icon(AppIcon::Download)
                                .label(download_label(size)),
                            cx,
                        )
                        .primary()
                        .disabled(unavailable.is_some() || imaging.build().is_none())
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            ask_to_download(selected, window, cx);
                        }),
                    ),
            )
    }
}

/// A notification when a model's download ends.
pub fn notify_download(event: &StoreEvent, window: &mut Window, cx: &mut App) {
    use gpui_kit::component::notification::Notification;
    let name =
        |id: &str| image_gen::catalog::model(id).map_or_else(|| widgets::i18n::t("The model"), |m| m.label());
    let notification = match event {
        StoreEvent::Installed(id) => {
            let on = imaging(cx).read(cx).tool_on(cx);
            Notification::success(if on {
                widgets::i18n::tf(
                    "{} is ready: the model can now make pictures.",
                    &[&name(id).as_str()],
                )
            } else {
                widgets::i18n::tf(
                    "{} is downloaded. Turn generate_image on in Settings → Tools to use it.",
                    &[&name(id).as_str()],
                )
            })
        }
        StoreEvent::Failed(id, error) => Notification::error(widgets::i18n::tf(
            "Downloading {} failed: {}",
            &[&name(id).as_str(), &error.as_str()],
        )),
        StoreEvent::Cancelled => return,
    };
    window.push_notification(notification, cx);
}

/// A notification when the engine's download fails (its success shows with the model's).
pub fn notify_engine(event: &StoreEvent, window: &mut Window, cx: &mut App) {
    use gpui_kit::component::notification::Notification;
    if let StoreEvent::Failed(_, error) = event {
        window.push_notification(
            Notification::error(widgets::i18n::tf(
                "Downloading the image engine failed: {}",
                &[&error.as_str()],
            )),
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use image_gen::catalog::MODELS;
    use image_gen::engine::BUILDS;

    use super::details;

    #[test]
    fn the_details_are_all_that_is_downloaded() {
        for model in MODELS {
            details(model, None).assert_adds_up();
            for build in BUILDS {
                details(model, Some(build)).assert_adds_up();
            }
        }
    }
}
