//! The image models Pistachio offers, from one that runs on any laptop to one that needs a large
//! machine. None ship with the app: each file is downloaded on request from a pinned Hugging Face
//! revision and checked against its size and SHA-256 (the LFS object id).
//!
//! The settings are stable-diffusion.cpp's own for each model (`docs/models/*.md` at release
//! `master-1154-3d0df00`). Tier 1's were also measured on an M3 Pro: about 9 s with Metal and
//! 17 s on four CPU threads for a 512 × 512 picture, model loading included.

/// What a file is to the engine: the server option it is passed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// A whole checkpoint (`--model`).
    Checkpoint,
    /// The diffusion model alone (`--diffusion-model`).
    Diffusion,
    /// The language model that reads the prompt (`--llm`).
    TextEncoder,
    /// The decoder from latents to pixels (`--vae`).
    Vae,
    /// The tiny decoder, for fast previews and decoding (`--taesd`).
    Taesd,
}

impl Role {
    pub fn option(self) -> &'static str {
        match self {
            Self::Checkpoint => "--model",
            Self::Diffusion => "--diffusion-model",
            Self::TextEncoder => "--llm",
            Self::Vae => "--vae",
            Self::Taesd => "--taesd",
        }
    }
}

/// One file of a model.
#[derive(Debug)]
pub struct ModelFile {
    /// Its name in the model's folder.
    pub name: &'static str,
    pub repo: &'static str,
    /// A full commit of `repo`.
    pub revision: &'static str,
    /// Its path in `repo`.
    pub path: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    pub role: Role,
}

impl ModelFile {
    pub fn url(&self) -> String {
        format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            self.repo, self.revision, self.path
        )
    }
}

/// How a model makes a picture: what goes in each request.
#[derive(Debug, Clone, Copy)]
pub struct Recipe {
    /// The side of a square picture, in pixels; other shapes keep about as many pixels.
    pub side: u32,
    pub steps: u32,
    pub cfg: f32,
    /// The sampler, when not the engine's default for the model.
    pub sampler: Option<&'static str>,
    pub flow_shift: Option<f32>,
    /// `proj` (the latent projected onto colors: nearly free) or `tae` (the tiny decoder).
    pub preview: &'static str,
}

/// Memory a model needs, in GB, to run well: on a Mac (shared memory), or on a graphics card
/// with the system's memory beside it.
#[derive(Debug, Clone, Copy)]
pub struct Needs {
    pub unified: u32,
    pub vram: u32,
    pub ram: u32,
}

#[derive(Debug)]
pub struct ImageModel {
    /// Stable id: the settings value and the folder name.
    pub id: &'static str,
    /// "Tiny", "Fast", …: where it sits among the others.
    pub tier: &'static str,
    pub name: &'static str,
    pub maker: &'static str,
    /// One line on what it is good at.
    pub note: &'static str,
    pub license: &'static str,
    pub files: &'static [ModelFile],
    /// Extra engine options at load time.
    pub load_args: &'static [&'static str],
    pub recipe: Recipe,
    /// The least it runs well with.
    pub needs: Needs,
    /// From here on it is the one to suggest.
    pub suggest: Needs,
    /// A better model took its place: it still works for those who have it, but is no longer
    /// offered or suggested.
    pub retired: bool,
}

impl ImageModel {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }

    /// `Tiny: SD-Turbo`.
    pub fn label(&self) -> String {
        format!("{}: {}", self.tier, self.name)
    }

    /// The width and height of a picture of `shape`: multiples of 64, about as many pixels as
    /// the square.
    pub fn dimensions(&self, shape: Shape) -> (u32, u32) {
        let side = f64::from(self.recipe.side);
        let round = |value: f64| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let value = ((value / 64.).round() as u32).max(1) * 64;
            value
        };
        let (long, short) = (
            round(side * (4f64 / 3.).sqrt()),
            round(side * 0.75f64.sqrt()),
        );
        match shape {
            Shape::Square => (round(side), round(side)),
            Shape::Portrait => (short, long),
            Shape::Landscape => (long, short),
        }
    }
}

/// The shape of a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Square,
    Portrait,
    Landscape,
}

impl Shape {
    pub fn from_id(id: &str) -> Self {
        match id {
            "portrait" => Self::Portrait,
            "landscape" => Self::Landscape,
            _ => Self::Square,
        }
    }
}

/// The ones offered, from the least demanding, then the retired ones.
pub static MODELS: &[ImageModel] = &[
    ImageModel {
        id: "sd-turbo",
        tier: "Tiny",
        name: "SD-Turbo",
        maker: "Stability AI",
        note: "Runs on any computer, even without a graphics card: a 512 × 512 picture in seconds \
               to a minute. Rough on details and hands.",
        license: "Stability AI Community License (free below US $1M yearly revenue)",
        files: &[
            ModelFile {
                name: "sd_turbo.safetensors",
                repo: "stabilityai/sd-turbo",
                revision: "b261bac6fd2cf515557d5d0707481eafa0485ec2",
                path: "sd_turbo.safetensors",
                size: 5_214_561_328,
                sha256: "3f067a1b943cf162f2b8f8588f6cf5824bd5b4c7d1d88d87164b9ca123616549",
                role: Role::Checkpoint,
            },
            ModelFile {
                name: "taesd.safetensors",
                repo: "madebyollin/taesd",
                revision: "614f76814bbe30edbe2e627ace1c2234c81a2c0e",
                path: "diffusion_pytorch_model.safetensors",
                size: 9_793_292,
                sha256: "db169d69145ec4ff064e49d99c95fa05d3eb04ee453de35824a6d0f325513549",
                role: Role::Taesd,
            },
        ],
        // 8-bit weights: the same picture in about half the memory (measured).
        load_args: &["--type", "q8_0"],
        recipe: Recipe {
            side: 512,
            steps: 1,
            cfg: 1.0,
            sampler: None,
            flow_shift: None,
            preview: "tae",
        },
        needs: Needs {
            unified: 8,
            vram: 4,
            ram: 8,
        },
        suggest: Needs {
            unified: 0,
            vram: 0,
            ram: 0,
        },
        retired: false,
    },
    ImageModel {
        id: "flux2-klein-4b",
        tier: "Fast",
        name: "FLUX.2 [klein] 4B",
        maker: "Black Forest Labs",
        note: "Sharp 1024 × 1024 pictures that follow the prompt closely, text included, in four \
               steps.",
        license: "Apache 2.0",
        files: &[
            ModelFile {
                name: "flux-2-klein-4b-Q4_0.gguf",
                repo: "leejet/FLUX.2-klein-4B-GGUF",
                revision: "3b1f5a9dc3abb32238b053aeb3d823c30afdacbd",
                path: "flux-2-klein-4b-Q4_0.gguf",
                size: 2_460_378_560,
                sha256: "d1023499ef3f2f82ff7c50e6778495195c1b6cc34835741778868428111f9ff4",
                role: Role::Diffusion,
            },
            ModelFile {
                name: "Qwen3-4B-Q4_K_M.gguf",
                repo: "unsloth/Qwen3-4B-GGUF",
                revision: "22c9fc8a8c7700b76a1789366280a6a5a1ad1120",
                path: "Qwen3-4B-Q4_K_M.gguf",
                size: 2_497_281_312,
                sha256: "f6f851777709861056efcdad3af01da38b31223a3ba26e61a4f8bf3a2195813a",
                role: Role::TextEncoder,
            },
            ModelFile {
                name: "flux2-vae.safetensors",
                repo: "Comfy-Org/Flux-2-Klein-4B",
                revision: "5b3abca5c0dc1ecd4eaf3340868d09063fc1c965",
                path: "split_files/vae/flux2-vae.safetensors",
                size: 336_211_292,
                sha256: "868fe7b343cc8f3a19dbcfcafbc3d5f888802be3f89bd81b65b3621a066ce8f3",
                role: Role::Vae,
            },
        ],
        load_args: &[],
        recipe: Recipe {
            side: 1024,
            steps: 4,
            cfg: 1.0,
            sampler: Some("euler"),
            flow_shift: None,
            preview: "proj",
        },
        needs: Needs {
            unified: 16,
            vram: 6,
            ram: 16,
        },
        suggest: Needs {
            unified: 16,
            vram: 6,
            ram: 16,
        },
        retired: false,
    },
    ImageModel {
        id: "z-image-turbo",
        tier: "Balanced",
        name: "Z-Image-Turbo 6B",
        maker: "Tongyi-MAI (Alibaba)",
        note: "Photo-like 1024 × 1024 pictures with good text, in eight steps: about twice the \
               time of Fast.",
        license: "Apache 2.0",
        files: &[
            ModelFile {
                name: "z_image_turbo-Q4_K.gguf",
                repo: "leejet/Z-Image-Turbo-GGUF",
                revision: "c61c0e422dc8b541b7548cf33a4ef8302b0f8085",
                path: "z_image_turbo-Q4_K.gguf",
                size: 3_864_250_304,
                sha256: "14b375ab4f226bc5378f68f37e899ef3c2242b8541e61e2bc1aff40976086fbd",
                role: Role::Diffusion,
            },
            ModelFile {
                name: "Qwen3-4B-Instruct-2507-Q4_K_M.gguf",
                repo: "unsloth/Qwen3-4B-Instruct-2507-GGUF",
                revision: "a06e946bb6b655725eafa393f4a9745d460374c9",
                path: "Qwen3-4B-Instruct-2507-Q4_K_M.gguf",
                size: 2_497_281_120,
                sha256: "3605803b982cb64aead44f6c1b2ae36e3acdb41d8e46c8a94c6533bc4c67e597",
                role: Role::TextEncoder,
            },
            ModelFile {
                name: "ae.safetensors",
                repo: "Comfy-Org/Z-Image-Turbo",
                revision: "6fc90a3b1b653e935a0d175e260736de25b84df5",
                path: "split_files/vae/ae.safetensors",
                size: 335_304_388,
                sha256: "afc8e28272cd15db3919bacdb6918ce9c1ed22e96cb12c4d5ed0fba823529e38",
                role: Role::Vae,
            },
        ],
        load_args: &[],
        recipe: Recipe {
            side: 1024,
            steps: 8,
            cfg: 1.0,
            sampler: None,
            flow_shift: None,
            preview: "proj",
        },
        needs: Needs {
            unified: 16,
            vram: 8,
            ram: 16,
        },
        suggest: Needs {
            unified: 24,
            vram: 8,
            ram: 16,
        },
        retired: false,
    },
    ImageModel {
        id: "flux3-klein",
        tier: "Most capable",
        name: "FLUX.3 [klein]",
        maker: "Black Forest Labs",
        note: "Rated well above Fast and Balanced in blind votes. Needs no more memory than \
               Balanced, but takes twice the steps.",
        license: "FLUX Kommunity License (free for business below US $5M yearly revenue)",
        files: &[
            ModelFile {
                name: "flux3-image-klein-Q4_K.gguf",
                repo: "leejet/flux-3-image-klein-GGUF",
                revision: "57dfa91df2284f4985a4107c399d05d12e0f9b63",
                path: "flux3-image-klein-Q4_K.gguf",
                size: 3_514_023_104,
                sha256: "19ddbfbed61da4bb16ebf169aaf48e9e5db43aba557be1ee537e9f00f586092e",
                role: Role::Diffusion,
            },
            ModelFile {
                name: "Qwen3VL-4B-Instruct-Q4_K_M.gguf",
                repo: "Qwen/Qwen3-VL-4B-Instruct-GGUF",
                revision: "1cd86afb9a95c410a6038ab3b40d8b578c892266",
                path: "Qwen3VL-4B-Instruct-Q4_K_M.gguf",
                size: 2_497_281_664,
                sha256: "66358cb18bb6b3b1b6675aa412c7a88ef01d228f481184d13668e5201c730a0a",
                role: Role::TextEncoder,
            },
            ModelFile {
                name: "flux2-vae.safetensors",
                repo: "Comfy-Org/Flux-2-Klein-4B",
                revision: "5b3abca5c0dc1ecd4eaf3340868d09063fc1c965",
                path: "split_files/vae/flux2-vae.safetensors",
                size: 336_211_292,
                sha256: "868fe7b343cc8f3a19dbcfcafbc3d5f888802be3f89bd81b65b3621a066ce8f3",
                role: Role::Vae,
            },
        ],
        load_args: &[],
        recipe: Recipe {
            side: 1024,
            steps: 16,
            cfg: 1.0,
            sampler: Some("euler"),
            flow_shift: None,
            preview: "proj",
        },
        needs: Needs {
            unified: 16,
            vram: 8,
            ram: 16,
        },
        suggest: Needs {
            unified: 32,
            vram: 12,
            ram: 16,
        },
        retired: false,
    },
    ImageModel {
        id: "qwen-image-2512",
        tier: "Most capable",
        name: "Qwen-Image-2512",
        maker: "Qwen (Alibaba)",
        note: "Replaced by FLUX.3 [klein], a third of the size.",
        license: "Apache 2.0",
        files: &[
            ModelFile {
                name: "qwen-image-2512-Q4_K_S.gguf",
                repo: "unsloth/Qwen-Image-2512-GGUF",
                revision: "899597deea5b6e8593a021684b4571e06b59ebea",
                path: "qwen-image-2512-Q4_K_S.gguf",
                size: 12_322_974_240,
                sha256: "d0599c73ce5ac83458497d3758596e6d7ca2a83203fea034de2b65e52dfd8d33",
                role: Role::Diffusion,
            },
            ModelFile {
                name: "Qwen2.5-VL-7B-Instruct-Q4_K_M.gguf",
                repo: "unsloth/Qwen2.5-VL-7B-Instruct-GGUF",
                revision: "68bb8bc4b7df5289c143aaec0ab477a7d4051aab",
                path: "Qwen2.5-VL-7B-Instruct-Q4_K_M.gguf",
                size: 4_683_072_384,
                sha256: "d16776dcd9a28d42758c2958ed3a752aabf20a305252cd64ff2be72b4a78c503",
                role: Role::TextEncoder,
            },
            ModelFile {
                name: "qwen_image_vae.safetensors",
                repo: "Comfy-Org/Qwen-Image",
                revision: "1f12b17be14c89b026c51a91d67c32f84bb047bc",
                path: "split_files/vae/qwen_image_vae.safetensors",
                size: 253_806_246,
                sha256: "a70580f0213e67967ee9c95f05bb400e8fb08307e017a924bf3441223e023d1f",
                role: Role::Vae,
            },
        ],
        load_args: &[],
        recipe: Recipe {
            side: 1024,
            steps: 20,
            cfg: 2.5,
            sampler: Some("euler"),
            flow_shift: Some(3.0),
            preview: "proj",
        },
        needs: Needs {
            unified: 32,
            vram: 12,
            ram: 32,
        },
        suggest: Needs {
            unified: 48,
            vram: 16,
            ram: 32,
        },
        retired: true,
    },
];

pub fn model(id: &str) -> Option<&'static ImageModel> {
    MODELS.iter().find(|model| model.id == id)
}

#[cfg(test)]
mod tests {
    use super::{MODELS, Shape};

    #[test]
    fn every_file_is_pinned() {
        for model in MODELS {
            assert!(!model.files.is_empty());
            for file in model.files {
                assert_eq!(file.revision.len(), 40, "{}", file.name);
                assert_eq!(file.sha256.len(), 64, "{}", file.name);
                assert!(
                    file.sha256
                        .chars()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                );
                assert!(file.size > 0);
                assert!(file.url().starts_with("https://huggingface.co/"));
                assert!(!file.name.contains('/'), "{}", file.name);
            }
        }
    }

    #[test]
    fn tiers_need_more_and_more() {
        let offered: Vec<_> = MODELS.iter().take_while(|model| !model.retired).collect();
        assert!(offered.windows(2).all(|pair| {
            pair[0].needs.unified <= pair[1].needs.unified
                && pair[0].suggest.unified < pair[1].suggest.unified
        }));
        // The retired ones come last.
        assert!(MODELS[offered.len()..].iter().all(|model| model.retired));
    }

    #[test]
    fn shapes_keep_the_pixels() {
        let klein = &MODELS[1];
        assert_eq!(klein.dimensions(Shape::Square), (1024, 1024));
        assert_eq!(klein.dimensions(Shape::Portrait), (896, 1152));
        assert_eq!(klein.dimensions(Shape::Landscape), (1152, 896));
        assert_eq!(MODELS[0].dimensions(Shape::Portrait), (448, 576));
    }
}
