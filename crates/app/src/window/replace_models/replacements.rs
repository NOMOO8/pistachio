//! Models that a better one took the place of. After an update, those who have such a model are
//! asked once whether to replace it: the new model is
//! downloaded first, and only then is the old one deleted.
//!
//! To replace another model: add the new one to its catalog, mark the old one `retired` there,
//! and add a row to [`REPLACEMENTS`].

use gpui_kit::{App, BorrowAppContext as _, Global};

use crate::app::settings::AppSettings;
use crate::app::ui_state::UiState;
use crate::imaging::{imaging, try_imaging};
use crate::models::store::{Downloadable as _, StoreEvent};
use crate::stt::models::{active_model, models as speech_models};

/// Which catalog the models are in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// [`crate::stt::catalog`].
    Speech,
    /// [`image_gen::catalog`].
    Image,
}

#[derive(Debug)]
pub struct Replacement {
    pub kind: Kind,
    /// The ids in the catalog.
    pub old: &'static str,
    pub new: &'static str,
    /// What the new one is better at, in a line.
    pub why: &'static str,
}

pub static REPLACEMENTS: &[Replacement] = &[
    Replacement {
        kind: Kind::Speech,
        old: "parakeet-v3",
        new: "parakeet-ultra",
        why: "Fewer mistakes in all 25 languages, at the same size.",
    },
    Replacement {
        kind: Kind::Image,
        old: "qwen-image-2512",
        new: "flux3-klein",
        why: "A third of the size. Free for business below US $5M yearly revenue.",
    },
];

/// The replacements the user started: the old model goes once the new one is there.
#[derive(Default)]
struct Started(Vec<&'static Replacement>);

impl Global for Started {}

/// Finishes replacements when their downloads end.
pub fn init(cx: &mut App) {
    cx.set_global(Started::default());
    cx.subscribe(&speech_models(cx), |_, event: &StoreEvent, cx| {
        on_store(Kind::Speech, event, cx);
    })
    .detach();
    if let Some(imaging) = try_imaging(cx) {
        let models = imaging.read(cx).models.clone();
        cx.subscribe(&models, |_, event: &StoreEvent, cx| {
            on_store(Kind::Image, event, cx);
        })
        .detach();
    }
}

fn on_store(kind: Kind, event: &StoreEvent, cx: &mut App) {
    let ended = cx.update_global(|started: &mut Started, _| {
        let (ended, going): (Vec<_>, Vec<_>) = started.0.drain(..).partition(|replacement| {
            replacement.kind == kind
                && match event {
                    StoreEvent::Installed(id) | StoreEvent::Failed(id, _) => replacement.new == *id,
                    // One download runs at a time.
                    StoreEvent::Cancelled => true,
                }
        });
        started.0 = going;
        ended
    });
    if matches!(event, StoreEvent::Installed(_)) {
        for replacement in ended {
            replacement.finish(cx);
        }
    }
}

/// The replacements to ask about: for the models that are here, and not asked before.
pub fn to_ask(cx: &App) -> Vec<&'static Replacement> {
    let asked = cx
        .try_global::<UiState>()
        .map(|state| &state.replacements_asked);
    REPLACEMENTS
        .iter()
        .filter(|replacement| replacement.is_due(cx))
        .filter(|replacement| asked.is_none_or(|asked| !asked.contains(replacement.old)))
        .collect()
}

/// The card with `replacements` was closed: those not started are not asked about again. One
/// that is still downloading is, should its download not finish.
pub fn closed(replacements: &[&'static Replacement], cx: &mut App) {
    let declined: Vec<_> = replacements
        .iter()
        .filter(|replacement| replacement.is_due(cx) && !replacement.is_started(cx))
        .map(|replacement| replacement.old.to_owned())
        .collect();
    UiState::update(cx, |state| state.replacements_asked.extend(declined));
}

impl Replacement {
    fn speech(id: &str) -> Option<&'static crate::stt::catalog::Model> {
        crate::stt::catalog::model(id)
    }

    fn image(id: &str) -> Option<&'static image_gen::catalog::ImageModel> {
        image_gen::catalog::model(id)
    }

    fn name(&self, id: &'static str) -> &'static str {
        match self.kind {
            Kind::Speech => Self::speech(id).map_or(id, |model| model.name),
            Kind::Image => Self::image(id).map_or(id, |model| model.name),
        }
    }

    pub fn old_name(&self) -> &'static str {
        self.name(self.old)
    }

    pub fn new_name(&self) -> &'static str {
        self.name(self.new)
    }

    fn is_installed(&self, id: &str, cx: &App) -> bool {
        match self.kind {
            Kind::Speech => speech_models(cx).read(cx).is_installed(id),
            Kind::Image => try_imaging(cx)
                .is_some_and(|imaging| imaging.read(cx).models.read(cx).is_installed(id)),
        }
    }

    /// Whether the old model is here and the new one is not.
    pub fn is_due(&self, cx: &App) -> bool {
        self.is_installed(self.old, cx) && !self.is_installed(self.new, cx)
    }

    fn is_started(&self, cx: &App) -> bool {
        cx.try_global::<Started>()
            .is_some_and(|started| started.0.iter().any(|other| other.old == self.old))
    }

    /// What replacing downloads.
    pub fn size(&self, cx: &App) -> u64 {
        match self.kind {
            Kind::Speech => Self::speech(self.new).map_or(0, |model| model.size()),
            Kind::Image => Self::image(self.new)
                .zip(try_imaging(cx))
                .map_or(0, |(model, imaging)| {
                    crate::imaging::ui::download_size(model, imaging.read(cx), cx)
                }),
        }
    }

    /// Bytes downloaded and in all, while the new model downloads.
    pub fn progress(&self, cx: &App) -> Option<(u64, u64)> {
        match self.kind {
            Kind::Speech => speech_models(cx)
                .read(cx)
                .download()
                .filter(|download| download.model.id == self.new)
                .map(|download| (download.done, download.total)),
            Kind::Image => try_imaging(cx)?
                .read(cx)
                .progress(Self::image(self.new)?, cx),
        }
    }

    /// Whether it can start now: no other model of its kind downloads, and pictures can be made
    /// on this computer.
    pub fn can_start(&self, cx: &App) -> bool {
        match self.kind {
            Kind::Speech => speech_models(cx).read(cx).download().is_none(),
            Kind::Image => try_imaging(cx).is_some_and(|imaging| {
                let imaging = imaging.read(cx);
                imaging.build().is_some() && imaging.models.read(cx).download().is_none()
            }),
        }
    }

    /// Downloads the new model; the old one is used until it is there, and deleted then.
    pub fn start(&'static self, cx: &mut App) {
        if !self.can_start(cx) || !self.is_due(cx) {
            return;
        }
        cx.default_global::<Started>().0.push(self);
        match self.kind {
            Kind::Speech => {
                if let Some(model) = Self::speech(self.new) {
                    speech_models(cx).update(cx, |models, cx| models.start_download(model, cx));
                }
            }
            Kind::Image => {
                if let Some(model) = Self::image(self.new) {
                    imaging(cx).update(cx, |imaging, cx| imaging.fetch(model, cx));
                }
            }
        }
    }

    pub fn cancel(&self, cx: &mut App) {
        match self.kind {
            Kind::Speech => speech_models(cx).update(cx, |models, _| models.cancel_download()),
            Kind::Image => imaging(cx).update(cx, |imaging, cx| imaging.cancel(cx)),
        }
    }

    /// The new model is here: it is used where the old one was, which is deleted.
    fn finish(&self, cx: &mut App) {
        match self.kind {
            Kind::Speech => {
                if active_model(cx).is_some_and(|model| model.id == self.old) {
                    AppSettings::update(cx, |s| self.new.clone_into(&mut s.speech_model));
                }
                speech_models(cx).update(cx, |models, cx| models.remove(self.old, cx));
            }
            Kind::Image => {
                let handle = imaging(cx);
                let active = handle.read(cx).active_model(cx);
                if active.is_some_and(|model| model.id == self.old) {
                    AppSettings::update(cx, |s| self.new.clone_into(&mut s.image_model));
                }
                if let Some(old) = Self::image(self.old) {
                    handle.update(cx, |imaging, cx| imaging.remove(old, cx));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{App, TestAppContext};
    use pretty_assertions::assert_eq;

    use super::{Kind, REPLACEMENTS, Replacement, Started, closed, to_ask};
    use crate::app::settings::AppSettings;
    use crate::app::ui_state::UiState;
    use crate::models::store::StoreEvent;
    use crate::stt::models::models;

    /// Every retired model has a replacement that is offered, and nothing else has one.
    #[test]
    fn the_retired_models_are_replaced() {
        let retired = |kind, id: &str| match kind {
            Kind::Speech => crate::stt::catalog::model(id).map(|model| model.retired),
            Kind::Image => image_gen::catalog::model(id).map(|model| model.retired),
        };
        for replacement in REPLACEMENTS {
            assert_eq!(retired(replacement.kind, replacement.old), Some(true));
            assert_eq!(retired(replacement.kind, replacement.new), Some(false));
        }
        let speech = crate::stt::catalog::MODELS.iter().filter(|m| m.retired);
        let image = image_gen::catalog::MODELS.iter().filter(|m| m.retired);
        assert_eq!(speech.count() + image.count(), REPLACEMENTS.len());
    }

    fn start(installed: &[&'static str], cx: &mut App) -> &'static Replacement {
        crate::stt::models::init_for_tests(installed, cx);
        cx.set_global(AppSettings {
            speech_model: "parakeet-v3".into(),
            ..AppSettings::default()
        });
        cx.set_global(UiState::default());
        super::init(cx);
        &REPLACEMENTS[0]
    }

    fn arrives(event: StoreEvent, cx: &mut TestAppContext) {
        cx.update(|cx| {
            models(cx).update(cx, |models, cx| {
                if let StoreEvent::Installed(id) = event {
                    models.set_installed(id);
                }
                cx.emit(event);
            });
        });
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    #[allow(clippy::unused_async)] // gpui tests take an async body
    async fn the_old_model_goes_once_the_new_one_is_there(cx: &mut TestAppContext) {
        let speech = cx.update(|cx| {
            let speech = start(&["parakeet-v3", "whisper-small"], cx);
            cx.default_global::<Started>().0.push(speech);
            speech
        });
        // A failed download keeps the old one, and it is asked about again.
        arrives(StoreEvent::Failed("parakeet-ultra", "offline".into()), cx);
        cx.update(|cx| {
            assert!(speech.is_due(cx) && !speech.is_started(cx));
            assert_eq!(cx.global::<AppSettings>().speech_model, "parakeet-v3");
            assert_eq!(to_ask(cx).len(), 1);
            cx.default_global::<Started>().0.push(speech);
        });
        arrives(StoreEvent::Installed("parakeet-ultra"), cx);
        cx.update(|cx| {
            assert!(!models(cx).read(cx).is_installed("parakeet-v3"));
            assert_eq!(cx.global::<AppSettings>().speech_model, "parakeet-ultra");
            assert!(to_ask(cx).is_empty());
        });
    }

    /// Another model that is in use stays in use; and downloading the new one from Settings
    /// deletes nothing.
    #[gpui_kit::test]
    #[allow(clippy::unused_async)]
    async fn only_what_was_asked_for_changes(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let speech = start(&["parakeet-v3", "whisper-small"], cx);
            AppSettings::update(cx, |s| s.speech_model = "whisper-small".into());
            cx.default_global::<Started>().0.push(speech);
        });
        arrives(StoreEvent::Installed("parakeet-ultra"), cx);
        cx.update(|cx| {
            assert!(!models(cx).read(cx).is_installed("parakeet-v3"));
            assert_eq!(cx.global::<AppSettings>().speech_model, "whisper-small");
            start(&["parakeet-v3"], cx);
        });
        arrives(StoreEvent::Installed("parakeet-ultra"), cx);
        cx.update(|cx| assert!(models(cx).read(cx).is_installed("parakeet-v3")));
    }

    #[gpui_kit::test]
    #[allow(clippy::unused_async)]
    async fn it_is_asked_once_and_only_for_what_is_here(cx: &mut TestAppContext) {
        cx.update(|cx| {
            start(&["whisper-small"], cx);
            assert!(to_ask(cx).is_empty());

            start(&["parakeet-v3"], cx);
            let asked = to_ask(cx);
            assert_eq!(asked.len(), 1);
            assert_eq!(asked[0].old, "parakeet-v3");
            // Closed while it downloads: asked again if that does not finish.
            cx.default_global::<Started>().0.push(asked[0]);
            closed(&asked, cx);
            assert_eq!(to_ask(cx).len(), 1);
            cx.default_global::<Started>().0.clear();
            closed(&asked, cx);
            assert!(to_ask(cx).is_empty());
        });
    }
}
