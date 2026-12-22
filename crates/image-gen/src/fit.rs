//! How each model fits this computer, and the one to suggest.

use local_models::hardware::{Hardware, Os};

use crate::catalog::{ImageModel, MODELS, Needs};

/// How a model would run here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Good,
    /// On the processor alone: it works, slowly.
    Slow,
    /// Too large for this computer's memory.
    TooBig,
}

/// Whole gibibytes, rounded (a "16 GB" Mac reports 16 GiB).
fn gib(bytes: u64) -> u32 {
    u32::try_from((bytes + (1 << 29)) >> 30).unwrap_or(u32::MAX)
}

/// Whether `hardware` meets `needs`, and how.
fn meets(hardware: &Hardware, needs: Needs) -> Fit {
    let ram = gib(hardware.ram);
    if hardware.os == Os::Macos && hardware.arm64 {
        return if ram >= needs.unified {
            Fit::Good
        } else {
            Fit::TooBig
        };
    }
    if let Some(gpu) = &hardware.gpu {
        let vram = gib(gpu.vram);
        let good = if gpu.unified {
            vram.min(ram) >= needs.unified
        } else {
            vram >= needs.vram && ram >= needs.ram
        };
        if good {
            return Fit::Good;
        }
    }
    if ram >= needs.ram {
        Fit::Slow
    } else {
        Fit::TooBig
    }
}

/// How `model` runs on `hardware`. The first tier is made for the processor, so there it is
/// good too.
pub fn fit(model: &ImageModel, hardware: &Hardware) -> Fit {
    match meets(hardware, model.needs) {
        Fit::Slow if model.id == MODELS[0].id => Fit::Good,
        fit => fit,
    }
}

/// The model to suggest: the most capable one this computer runs well and comfortably.
pub fn suggested(hardware: &Hardware) -> &'static ImageModel {
    MODELS
        .iter()
        .rev()
        .filter(|model| !model.retired)
        .find(|model| {
            fit(model, hardware) == Fit::Good && meets(hardware, model.suggest) == Fit::Good
        })
        .unwrap_or(&MODELS[0])
}

#[cfg(test)]
mod tests {
    use local_models::hardware::{Gpu, Hardware, Os, Vendor};

    use super::{Fit, fit, suggested};
    use crate::catalog::MODELS;

    const GB: u64 = 1 << 30;

    fn computer(os: Os, arm64: bool, ram: u64, gpu: Option<(u64, bool)>) -> Hardware {
        Hardware {
            os,
            arm64,
            os_version: Some((26, 1)),
            cpu: String::new(),
            apple: None,
            gpu_cores: None,
            ram: ram * GB,
            gpu: gpu.map(|(vram, unified)| Gpu {
                name: "card".into(),
                vendor: Vendor::Nvidia,
                vram: vram * GB,
                unified,
                driver: Some(580),
            }),
            avx512: false,
            free_disk: None,
            tools: Vec::new(),
        }
    }

    #[test]
    fn macs_get_what_their_memory_holds() {
        let air = computer(Os::Macos, true, 8, None);
        assert_eq!(suggested(&air).id, "sd-turbo");
        assert_eq!(fit(&MODELS[1], &air), Fit::TooBig);
        assert_eq!(
            suggested(&computer(Os::Macos, true, 16, None)).id,
            "flux2-klein-4b"
        );
        assert_eq!(
            suggested(&computer(Os::Macos, true, 24, None)).id,
            "z-image-turbo"
        );
        assert_eq!(
            fit(&MODELS[3], &computer(Os::Macos, true, 16, None)),
            Fit::Good
        );
        assert_eq!(
            suggested(&computer(Os::Macos, true, 36, None)).id,
            "flux3-klein"
        );
        assert_eq!(
            suggested(&computer(Os::Macos, true, 64, None)).id,
            "flux3-klein"
        );
    }

    #[test]
    fn graphics_cards_and_processors() {
        let laptop = computer(Os::Windows, false, 8, None);
        assert_eq!(fit(&MODELS[0], &laptop), Fit::Good);
        assert_eq!(fit(&MODELS[1], &laptop), Fit::TooBig);
        let office = computer(Os::Windows, false, 16, None);
        assert_eq!(fit(&MODELS[1], &office), Fit::Slow);
        assert_eq!(suggested(&office).id, "sd-turbo");
        let gamer = computer(Os::Windows, false, 32, Some((8, false)));
        assert_eq!(suggested(&gamer).id, "z-image-turbo");
        assert_eq!(fit(&MODELS[3], &gamer), Fit::Good);
        let workstation = computer(Os::Linux, false, 64, Some((24, false)));
        assert_eq!(suggested(&workstation).id, "flux3-klein");
    }
}
