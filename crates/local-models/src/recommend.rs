//! Four suggestions for a computer: tiny, fast, balanced and most capable.
//!
//! Every way to run a catalog model here is weighed ([`choices`]): an engine that runs on this
//! platform and loads the build, the memory it takes, and two speeds. Decoding is estimated from
//! the memory bandwidth (it reads every active weight once per token) or, for engines that stream
//! weights from the disk, measured. Reading the prompt is estimated from the graphics' compute: an
//! agent's first message is thousands of tokens (instructions and tools), so a model that writes
//! quickly can still keep you waiting minutes for its first word. A model too large for a graphics
//! card can still run with llama.cpp, which keeps what does not fit (a mixture of experts' experts first) in the
//! system's memory: slower, by how much of each token's reading happens there. Ways under 5 tokens
//! a second are left out.
//!
//! Each tier then takes the most capable model (the catalog's curated rank) that reaches its
//! speeds, a different model per tier, each faster tier clearly faster than the one before. Tiny
//! goes by size instead: the most capable model of at most
//! [`TINY_PARAMS_B`](crate::catalog::TINY_PARAMS_B) billion parameters, which nearly any computer
//! runs, picked first so that it is never taken by a faster tier, in its lightest download. A tier
//! no better than Tiny is left out rather than filled with a weaker model. For each model the
//! default is the best engine that installs unattended; a specialized engine is offered next to it
//! when it is clearly faster.

use crate::catalog::{
    Asset, Build, Catalog, Effort, Engine, Format, Install, Model, MoeCache, Speed,
};
use crate::hardware::{Accel, AppleTier, Hardware};

const GB: f64 = 1e9;
const MIB: f64 = 1_048_576.;
/// Slower than this is not worth suggesting (more than 5 tokens a second, with a margin).
pub const MIN_TPS: f64 = 6.;
/// Context the engine is started with (or the model's own, when smaller): enough for an agent's
/// instructions and tools, a conversation and files.
pub const CONTEXT: u64 = 32_768;
/// A specialized engine is offered only when it is at least this much faster.
const SPECIALIZED_GAIN: f64 = 1.15;
/// A faster tier's model is at least this much faster than the slower tier's.
const FASTER: f64 = 1.3;
/// Tokens of an agent's first message: pi's instructions, its tools' descriptions and a
/// project's `AGENTS.md`. Later messages reuse what the engine already read.
pub const FIRST_PROMPT: f64 = 8_000.;
/// Graphics memory (GB) a mixture of experts takes besides its cache of experts when they stay in
/// the system's memory: attention and shared weights, the context's cache, llama.cpp's buffers
/// (an 8 GB RTX 4060 Laptop ran Qwen4 with a 2.3 GB cache at 64K context, about 5 GB besides).
const BESIDE_MOE_CACHE: f64 = 4.5;
/// The least graphics memory (MiB) worth a cache of experts.
const MIN_MOE_CACHE_MIB: u64 = 1024;
/// Share of the reads from the system's memory that a cache of experts serves from the card
/// instead: set so that decoding is about 1.8x faster than with a fixed split, as llama.cpp's PR
/// 33612 and Unsloth's Qwen4 guide measured. (That laptop decoded Qwen4 at Q4 at 37 tok/s, where
/// this estimates 28: on the safe side.)
const MOE_CACHE_HITS: f64 = 0.68;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// A small model (see [`Model::is_tiny`]), whatever the computer.
    Tiny,
    Fast,
    Balanced,
    Capable,
}

impl Tier {
    pub const ALL: [Self; 4] = [Self::Tiny, Self::Fast, Self::Balanced, Self::Capable];

    pub fn label(self) -> &'static str {
        match self {
            Self::Tiny => "Tiny",
            Self::Fast => "Fast",
            Self::Balanced => "Balanced",
            Self::Capable => "Most capable",
        }
    }

    /// Tokens a second it must reach.
    pub fn min_tps(self) -> f64 {
        match self {
            Self::Tiny => MIN_TPS,
            Self::Fast => 30.,
            Self::Balanced => 15.,
            Self::Capable => MIN_TPS,
        }
    }

    /// Seconds it may take to read an agent's first message ([`FIRST_PROMPT`]) before it starts
    /// answering. Tiny has no limit: it is there to be tried on any computer.
    pub fn max_first_reply(self) -> f64 {
        match self {
            Self::Tiny => f64::INFINITY,
            Self::Fast => 20.,
            Self::Balanced => 60.,
            Self::Capable => 180.,
        }
    }
}

/// One way to run a model here.
#[derive(Debug, Clone)]
pub struct Choice {
    pub model: &'static Model,
    pub build: &'static Build,
    pub engine: &'static Engine,
    /// The engine's platform key, like `macos-arm64-metal`.
    pub platform: String,
    pub accel: Accel,
    /// Decoding speed in tokens a second.
    pub tps: f64,
    /// Estimated speed of reading the prompt, in tokens a second.
    pub prompt_tps: f64,
    /// Where `tps` comes from when it was measured rather than estimated.
    pub measured: Option<&'static Speed>,
    /// Bytes of memory it takes while running.
    pub memory: u64,
    /// The weights do not fit in memory; the engine reads them from the disk as needed.
    pub streams: bool,
    /// Bytes kept in the system's memory beside the graphics card, which runs the rest.
    pub offloaded: u64,
    /// The card's memory for llama.cpp's cache of the experts in use, when a mixture of experts
    /// is too large for an NVIDIA card.
    pub moe_cache: Option<MoeCache>,
    pub context: u64,
    /// Bytes downloaded: the engine (when not installed) and the model.
    pub download: u64,
    /// Build tools it needs that are not on this computer.
    pub missing_tools: Vec<String>,
}

impl Choice {
    /// Stable id of the setup: `<model>/<build>/<engine>`.
    pub fn key(&self) -> String {
        format!("{}/{}/{}", self.model.id, self.build.id, self.engine.id)
    }

    pub fn is_easy(&self) -> bool {
        self.engine.effort == Effort::Easy
    }

    /// Seconds before the answer to an agent's first message starts.
    pub fn first_reply(&self) -> f64 {
        FIRST_PROMPT / self.prompt_tps.max(0.1)
    }

    /// Whether it is fast enough for `tier`: writing, and reading an agent's first message.
    fn serves(&self, tier: Tier, floor: f64) -> bool {
        self.tps >= floor && self.first_reply() <= tier.max_first_reply()
    }
}

#[derive(Debug, Clone)]
pub struct Suggestion {
    pub tier: Tier,
    pub model: &'static Model,
    /// The best engine that installs unattended; `None` when only a specialized one runs it.
    pub default: Option<Choice>,
    /// A faster engine that takes more steps (a local build).
    pub specialized: Option<Choice>,
}

/// Bytes an engine itself takes to download.
pub fn engine_download(engine: &Engine, platform: &str) -> u64 {
    match &engine.install {
        Install::Archive { assets, .. } => assets.get(platform).map_or(0, Asset::download),
        Install::Build { source, .. } => source.size,
        Install::Python { packages_size, .. } => {
            let python = python_env::catalog::platform();
            packages_size + python.map_or(0, |p| p.uv_size + p.python_size)
        }
    }
}

/// Every way to run a catalog model on `hardware` at [`MIN_TPS`] or more, fastest first.
pub fn choices(hardware: &Hardware, catalog: &'static Catalog) -> Vec<Choice> {
    let mut all = Vec::new();
    for model in &catalog.models {
        for build in &model.builds {
            for engine in build.engines.iter().filter_map(|id| catalog.engine(id)) {
                if let Some(choice) = weigh(hardware, model, build, engine) {
                    all.push(choice);
                }
            }
        }
    }
    all.sort_by(|a, b| b.tps.total_cmp(&a.tps));
    all
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn weigh(
    hardware: &Hardware,
    model: &'static Model,
    build: &'static Build,
    engine: &'static Engine,
) -> Option<Choice> {
    if !engine.formats.contains(&build.format) || !engine.runs(model) || !allowed(hardware, engine)
    {
        return None;
    }
    let size = build.size as f64 / GB;
    // n-gram tables stay on the disk: the engine reads the rows a token needs.
    let tables = build.table_size() as f64 / GB;
    let context = model.context.min(CONTEXT);
    // The context's cache, and the engine's own (a Python one takes more).
    let overhead = if model.total_params_b > 10. { 2.0 } else { 1.0 }
        + if matches!(engine.install, Install::Python { .. }) {
            0.8
        } else {
            0.3
        };
    let platforms = hardware.platforms();
    for (platform, accel) in platforms
        .iter()
        .filter(|(key, _)| engine.platforms.contains(key))
    {
        let Some(efficiency) = engine.efficiency.get(accel.key()) else {
            continue;
        };
        let budget = hardware.budget(*accel) as f64 / GB;
        // TurboFieldfare keeps a small core in memory and streams the rest by design.
        let resident = if build.format == Format::Gturbo {
            3.0
        } else {
            size - tables + overhead
        };
        let fits = resident <= budget;
        let streams = !fits && engine.streams_experts && model.is_moe();
        // On a graphics card of its own, what does not fit stays in the system's memory.
        let beside = hardware.beside_card() as f64 / GB;
        let offloads = !fits
            && !streams
            && offloads(engine)
            && matches!(accel, Accel::Cuda | Accel::Vulkan)
            && beside > 0.
            && resident <= budget + beside;
        if !fits && !streams && !offloads {
            // Perhaps on the next platform (the CPU, with the system memory).
            continue;
        }
        // A mixture of experts too large for an NVIDIA card keeps its experts in the system's
        // memory, and the card a cache of those in use.
        let moe_cache = (offloads
            && *accel == Accel::Cuda
            && model.is_moe()
            && !engine.moe_cache_args.is_empty())
        .then(|| {
            let mib = ((budget - BESIDE_MOE_CACHE).min(resident - budget) * GB / MIB) as u64;
            (mib >= MIN_MOE_CACHE_MIB).then_some(MoeCache { mib })
        })
        .flatten();
        // The share of each token's reading that happens in the system's memory.
        let away = if offloads {
            let away = (resident - budget) / resident;
            if moe_cache.is_some() {
                away * (1. - MOE_CACHE_HITS)
            } else {
                away
            }
        } else {
            0.
        };
        // When weights come from the disk the bandwidth says little: only measured speeds count
        // there. Elsewhere a measurement on other hardware would mislead, so it is estimated.
        let from_disk = streams || build.format == Format::Gturbo;
        let measured = from_disk
            .then(|| measured(hardware, model, engine, *accel))
            .flatten();
        let tps = match (measured, from_disk) {
            (Some(speed), _) => speed.tps,
            (None, true) => continue,
            (None, false) => {
                // A mixture of experts reads more than its active weights: attention, shared
                // experts and the router (fitted to llama.cpp and Splash measurements).
                // Lookup tables fill their part of the file, but a token reads only a few rows.
                let read = model.read_params_b();
                let share = model.active_params_b / read;
                // The weights read through: the files without their tables, or where the
                // catalog does not mark them, the share of parameters outside them.
                let weights = if tables > 0. {
                    size - tables
                } else {
                    size * (read / model.total_params_b)
                };
                let per_token = weights
                    * if model.is_moe() {
                        (share * 1.4 + 0.02).min(1.)
                    } else {
                        share
                    };
                // Time per token: the card's part at its bandwidth, the rest at the system's.
                let card = hardware.bandwidth(*accel);
                let system = hardware.bandwidth(Accel::Cpu);
                let seconds = per_token.max(0.1) * ((1. - away) / card + away / system);
                // Its MTP layer drafts the next tokens, which one pass then checks.
                let mtp = if model.mtp_args(engine).is_empty() {
                    1.
                } else {
                    model.mtp_speedup
                };
                efficiency * mtp / seconds
            }
        };
        if tps < MIN_TPS {
            return None;
        }
        let mut prompt_tps = prompt_speed(hardware, *accel, model);
        if offloads || from_disk {
            // Weights cross to the graphics for each batch, or come from the disk.
            prompt_tps *= 0.5;
        }
        let download = build.size + engine_download(engine, platform);
        if hardware
            .free_disk
            .is_some_and(|free| free < download + download / 10)
        {
            return None;
        }
        return Some(Choice {
            model,
            build,
            engine,
            platform: platform.clone(),
            accel: *accel,
            tps,
            prompt_tps,
            measured,
            memory: ((if streams { budget.min(size) } else { resident }) * GB) as u64,
            streams,
            offloaded: if offloads {
                ((resident - budget) * GB) as u64
            } else {
                0
            },
            moe_cache,
            context,
            download,
            missing_tools: engine
                .requires
                .tools
                .iter()
                .filter(|tool| !hardware.has_tool(tool))
                .cloned()
                .collect(),
        });
    }
    None
}

/// Whether the engine fits a model to the graphics card's memory itself, keeping the rest in
/// the system's: llama.cpp's `--fit` (on by default) when the launch does not fix the layers.
fn offloads(engine: &Engine) -> bool {
    engine.formats == [Format::Gguf]
        && !engine.streams_experts
        && !engine.launch.iter().any(|arg| arg == "--n-gpu-layers")
}

/// Estimated tokens a second at reading a prompt with `accel`, which is bound by compute. For a
/// 7B model at 4 bits: an Apple chip's graphics cores times what each reads (llama.cpp's Apple
/// Silicon benchmarks), a graphics card by its class (its bandwidth stands in for it), the
/// processor by its memory. Scaled by the parameters each token goes through.
fn prompt_speed(hardware: &Hardware, accel: Accel, model: &Model) -> f64 {
    let seven_b = match (accel, hardware.apple) {
        (Accel::Metal, Some(chip)) => {
            let cores = hardware.gpu_cores.map_or_else(
                || match chip.tier {
                    AppleTier::Base => 10.,
                    AppleTier::Pro => 18.,
                    AppleTier::Max => 36.,
                    AppleTier::Ultra => 72.,
                },
                f64::from,
            );
            let per_core = match chip.generation {
                1 => 14.6,
                2 => 18.,
                3 => 19.,
                4 => 22.,
                // The M5's graphics have matrix units of their own.
                _ => 45.,
            };
            cores * per_core
        }
        (Accel::Cuda, _) => 12. * hardware.bandwidth(accel),
        (Accel::Vulkan | Accel::Metal, _) => {
            // Graphics in the processor have fewer units than a card of the same bandwidth.
            let shared = hardware.gpu.as_ref().is_some_and(|gpu| gpu.unified);
            (if shared { 4. } else { 6. }) * hardware.bandwidth(accel)
        }
        (Accel::Cpu, _) => 0.9 * hardware.bandwidth(accel),
    };
    // An MoE's experts make prompt reading less efficient than its active share suggests.
    let through = if model.is_moe() {
        (model.active_params_b * 1.5).min(model.read_params_b())
    } else {
        model.read_params_b()
    };
    seven_b * 7. / through.max(0.5)
}

/// Whether the engine can run here at all (system version, chip, CPU features).
fn allowed(hardware: &Hardware, engine: &Engine) -> bool {
    let requires = &engine.requires;
    requires
        .min_macos
        .as_deref()
        .is_none_or(|version| hardware.macos_at_least(version))
        && requires
            .apple_chip_min
            .is_none_or(|min| hardware.apple.is_some_and(|chip| chip.generation >= min))
        && (!requires.avx512 || hardware.avx512)
}

/// A measured speed for this engine on similar hardware: the same kind of chip, and the most
/// memory that is not more than this computer has.
#[allow(clippy::cast_precision_loss)]
fn measured(
    hardware: &Hardware,
    model: &'static Model,
    engine: &Engine,
    accel: Accel,
) -> Option<&'static Speed> {
    let chip = match accel {
        Accel::Metal => "apple",
        Accel::Cuda | Accel::Vulkan => "nvidia",
        Accel::Cpu => "cpu",
    };
    let ram = hardware.ram as f64 / GB;
    model
        .speeds
        .iter()
        .filter(|speed| speed.engine == engine.id && speed.chip == chip)
        .filter(|speed| speed.ram_gb.is_some_and(|gb| gb <= ram * 1.1))
        .max_by(|a, b| a.ram_gb.unwrap_or(0.).total_cmp(&b.ram_gb.unwrap_or(0.)))
}

/// Up to four suggestions in [`Tier::ALL`]'s order (Tiny, then the fastest first); a tier no
/// model reaches, or none better than Tiny, is left out.
pub fn suggest(hardware: &Hardware, catalog: &'static Catalog) -> Vec<Suggestion> {
    suggest_among(catalog, choices(hardware, catalog))
}

/// [`suggest`] from the ways in `all` only ([`choices`], fastest first).
pub fn suggest_among(catalog: &'static Catalog, all: Vec<Choice>) -> Vec<Suggestion> {
    let mut taken: Vec<&str> = Vec::new();
    // Tiny first: the most capable small model that runs here.
    let tiny = catalog
        .models
        .iter()
        .filter(|model| model.is_tiny())
        .filter_map(|model| {
            let ways: Vec<&Choice> = all
                .iter()
                .filter(|c| c.model.id == model.id && c.serves(Tier::Tiny, Tier::Tiny.min_tps()))
                .collect();
            let shown = pick_for(Tier::Tiny, &ways, Effort::Easy)
                .or_else(|| pick_for(Tier::Tiny, &ways, Effort::Involved))?;
            Some((model, shown.tps))
        })
        .max_by(|(a, a_tps), (b, b_tps)| a.quality.cmp(&b.quality).then(a_tps.total_cmp(b_tps)))
        .map(|(model, _)| {
            taken.push(&model.id);
            suggestion(Tier::Tiny, model, &all, Tier::Tiny.min_tps())
        });
    // A larger model that is no better than Tiny is not worth its size.
    let better_than = tiny.as_ref().map_or(0, |tiny| tiny.model.quality);
    let mut picks = Vec::new();
    // The most capable model first; each faster tier then takes the most capable model that is
    // clearly faster than the tier before. So speed rises and capability falls from tier to tier.
    let mut slowest: Option<f64> = None;
    for tier in [Tier::Capable, Tier::Balanced, Tier::Fast] {
        let floor = slowest.map_or(0., |tps| tps * FASTER).max(tier.min_tps());
        let ways = |model: &Model| -> Vec<&Choice> {
            all.iter()
                .filter(|c| c.model.id == model.id && c.serves(tier, floor))
                .collect()
        };
        let best = catalog
            .models
            .iter()
            .filter(|model| !taken.contains(&model.id.as_str()) && model.quality > better_than)
            .filter_map(|model| {
                let ways = ways(model);
                let shown = pick(&ways, Effort::Easy).or_else(|| pick(&ways, Effort::Involved))?;
                Some((model, shown.tps))
            })
            .max_by(|(a, a_tps), (b, b_tps)| {
                a.quality.cmp(&b.quality).then(a_tps.total_cmp(b_tps))
            });
        let Some((model, tps)) = best else {
            continue;
        };
        slowest = Some(tps);
        taken.push(&model.id);
        picks.push(suggestion(tier, model, &all, floor));
    }
    picks.extend(tiny);
    picks.reverse();
    picks
}

/// Why there are fewer than four `suggestions` for `hardware` (none of the faster tiers is
/// reached by a model better than Tiny's), as a title and a sentence; `None` with all four,
/// or with none at all.
pub fn fewer_note(hardware: &Hardware, suggestions: &[Suggestion]) -> Option<(String, String)> {
    let count = suggestions.len();
    if count == 0 || count >= Tier::ALL.len() {
        return None;
    }
    let has = |tier: Tier| suggestions.iter().any(|s| s.tier == tier);
    let missing: Vec<Tier> = [Tier::Fast, Tier::Balanced, Tier::Capable]
        .into_iter()
        .filter(|tier| !has(*tier))
        .collect();
    // The loosest speeds among the tiers left out: no model reached even those.
    let loosest = missing
        .iter()
        .copied()
        .max_by(|a, b| a.max_first_reply().total_cmp(&b.max_first_reply()))?;
    let names: Vec<&str> = missing.iter().map(|tier| tier.label()).collect();
    let left_out = match names.as_slice() {
        [one] => format!("{one} is"),
        [a, b] => format!("{a} and {b} are"),
        _ => format!("{} are", names.join(", ")),
    };
    let than = suggestions
        .iter()
        .find(|s| s.tier == Tier::Tiny)
        .map_or_else(String::new, |tiny| {
            format!(" better than {}", tiny.model.name)
        });
    let within = match loosest.max_first_reply() {
        seconds if seconds.is_infinite() => String::new(),
        seconds if seconds <= 60. => format!(" within {seconds:.0} seconds"),
        seconds => format!(" within {:.0} minutes", seconds / 60.),
    };
    let processor = hardware.gpu.is_none() && hardware.apple.is_none();
    let body = format!(
        "{}no model{than} reads an agent's first message{within} and writes at least {:.0} \
         tokens a second, so {left_out} left out.{}",
        if processor {
            "With models running on the processor, "
        } else {
            "Here, "
        },
        loosest.min_tps(),
        if processor {
            " Graphics that models can use would make room for them."
        } else {
            ""
        }
    );
    Some((
        format!("{count} suggestions, not {}", Tier::ALL.len()),
        body,
    ))
}

/// `model` for `tier`: the ways fast enough for it.
fn suggestion(tier: Tier, model: &'static Model, all: &[Choice], floor: f64) -> Suggestion {
    let fits: Vec<&Choice> = all
        .iter()
        .filter(|c| c.model.id == model.id && c.serves(tier, floor))
        .collect();
    // A default is always offered when an unattended engine runs the model at all, even
    // when only the specialized one reaches the tier's speed.
    let any: Vec<&Choice> = all.iter().filter(|c| c.model.id == model.id).collect();
    let default =
        pick_for(tier, &fits, Effort::Easy).or_else(|| pick_for(tier, &any, Effort::Easy));
    let specialized = pick_for(tier, &fits, Effort::Involved).filter(|special| {
        default
            .as_ref()
            .is_none_or(|default| special.tps >= default.tps * SPECIALIZED_GAIN)
    });
    Suggestion {
        tier,
        model,
        default,
        specialized,
    }
}

/// The best way with engines of `effort`: the most precise build, the faster on a tie. Builds
/// of about the same bits per weight (a 4-bit GGUF and a 4-bit MLX) are equally precise.
fn pick(ways: &[&Choice], effort: Effort) -> Option<Choice> {
    ways.iter()
        .filter(|c| c.engine.effort == effort)
        .max_by(|a, b| {
            precision(a)
                .cmp(&precision(b))
                .then(a.tps.total_cmp(&b.tps))
        })
        .map(|c| (*c).clone())
}

/// Whole bits per weight of the choice's build, leaving out lookup tables its catalog entry marks
/// (stored at their own precision, which says nothing of the model's).
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn precision(choice: &Choice) -> i64 {
    let (model, build) = (choice.model, choice.build);
    let tables = build.table_size();
    let (bytes, params) = if tables > 0 {
        (
            build.size - tables,
            model.total_params_b - model.table_params_b,
        )
    } else {
        (build.size, model.total_params_b)
    };
    (bytes as f64 * 8. / (params * GB).max(1.)).floor() as i64
}

/// For [`Tier::Tiny`], whose point is to be light: the smallest download (the model and its
/// engine, so a single-file engine before a Python one), the faster engine on a tie. Other
/// tiers [`pick`].
fn pick_for(tier: Tier, ways: &[&Choice], effort: Effort) -> Option<Choice> {
    if tier != Tier::Tiny {
        return pick(ways, effort);
    }
    ways.iter()
        .filter(|c| c.engine.effort == effort)
        .max_by(|a, b| b.download.cmp(&a.download).then(a.tps.total_cmp(&b.tps)))
        .map(|c| (*c).clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::catalog;
    use crate::hardware::{AppleChip, AppleTier, Gpu, Os, Vendor};

    fn mac(generation: u32, tier: AppleTier, gb: u64, version: (u32, u32)) -> Hardware {
        Hardware {
            os: Os::Macos,
            arm64: true,
            os_version: Some(version),
            cpu: String::new(),
            apple: Some(AppleChip { generation, tier }),
            gpu_cores: None,
            ram: gb * 1_000_000_000,
            gpu: None,
            avx512: false,
            free_disk: Some(500_000_000_000),
            tools: vec![],
        }
    }

    fn pc(gpu: Option<Gpu>, gb: u64) -> Hardware {
        Hardware {
            os: Os::Linux,
            arm64: false,
            os_version: None,
            cpu: String::new(),
            apple: None,
            gpu_cores: None,
            ram: gb * 1_000_000_000,
            gpu,
            avx512: false,
            free_disk: Some(500_000_000_000),
            tools: vec!["cmake".into(), "c++".into()],
        }
    }

    /// An Intel `MacBook` Pro (2019): llama.cpp's Intel build, on the processor.
    fn intel_mac(gb: u64) -> Hardware {
        Hardware {
            os: Os::Macos,
            arm64: false,
            os_version: Some((15, 7)),
            cpu: "Intel(R) Core(TM) i7-9750H CPU @ 2.60GHz".into(),
            apple: None,
            gpu_cores: None,
            ram: gb * 1_000_000_000,
            gpu: None,
            avx512: false,
            free_disk: Some(500_000_000_000),
            tools: vec![],
        }
    }

    #[test]
    fn intel_macs_run_models_on_the_processor() {
        for gb in [8, 16, 32] {
            let suggestions = suggest(&intel_mac(gb), catalog());
            check(&suggestions);
            assert!(
                !suggestions.is_empty(),
                "a {gb} GB Intel Mac runs something"
            );
            for choice in suggestions.iter().flat_map(|s| s.default.iter()) {
                assert_eq!(choice.platform, "macos-x64-cpu");
                assert_eq!(choice.engine.id, "llama-cpp");
            }
        }
    }

    #[test]
    fn says_why_a_processor_gets_fewer_suggestions() {
        let mut thinkpad = pc(None, 33);
        thinkpad.cpu = "13th Gen Intel(R) Core(TM) i7-1360P".into();
        let suggestions = suggest(&thinkpad, catalog());
        assert!(suggestions.len() < 4);
        let (title, body) = fewer_note(&thinkpad, &suggestions).unwrap();
        assert_eq!(title, format!("{} suggestions, not 4", suggestions.len()));
        assert!(body.starts_with("With models running on the processor, no model better than"));
        assert!(body.contains("Balanced"), "{body}");
        assert!(body.contains("within 60 seconds"), "{body}");
    }

    fn check(suggestions: &[Suggestion]) {
        let mut models: Vec<_> = suggestions.iter().map(|s| &s.model.id).collect();
        models.dedup();
        assert_eq!(models.len(), suggestions.len(), "one model per tier");
        for s in suggestions {
            let some = s.default.iter().chain(&s.specialized);
            for choice in some.clone() {
                assert!(choice.tps >= MIN_TPS, "{} {}", s.model.id, choice.tps);
                assert_eq!(choice.model.id, s.model.id);
            }
            assert!(
                some.clone().any(|c| c.tps >= s.tier.min_tps()),
                "{}",
                s.model.id
            );
            assert!(s.default.is_some() || s.specialized.is_some());
            if let Some(default) = &s.default {
                assert_eq!(default.engine.effort, Effort::Easy);
            }
        }
    }

    #[test]
    fn suggests_four_on_a_mid_range_mac() {
        let suggestions = suggest(&mac(3, AppleTier::Pro, 18, (26, 0)), catalog());
        check(&suggestions);
        assert_eq!(suggestions.len(), 4);
        let tiers: Vec<_> = suggestions.iter().map(|s| s.tier).collect();
        assert_eq!(tiers, Tier::ALL);
        // On a Mac, the default for a model with an equally precise MLX build is not llama.cpp.
        let all = choices(&mac(3, AppleTier::Pro, 18, (26, 0)), catalog());
        let qwen: Vec<_> = all
            .iter()
            .filter(|c| c.model.id == "qwen3.5-4b" && c.serves(Tier::Balanced, 0.))
            .collect();
        assert_eq!(pick(&qwen, Effort::Easy).unwrap().engine.id, "rapid-mlx");
    }

    /// Its trained 4-bit weights where they fit (a 24 GB card, a 36 GB Mac), a 3-bit build on a
    /// 24 GB Mac.
    #[test]
    fn muse_glimmer_leads_where_it_fits() {
        let build = |hardware: &Hardware| {
            let suggestions = suggest(hardware, catalog());
            check(&suggestions);
            let best = suggestions.last().unwrap();
            assert_eq!(best.tier, Tier::Capable);
            assert_eq!(best.model.id, "muse-glimmer-1.5-30b");
            best.default.as_ref().unwrap().build.id.clone()
        };
        assert_eq!(build(&pc(Some(rtx_4090()), 64)), "gguf-ud-q4_k_xl");
        let mac = |gb, macos| mac(4, AppleTier::Pro, gb, macos);
        assert_eq!(build(&mac(36, (26, 0))), "gguf-ud-q4_k_xl");
        // With its draft model where Splash runs (macOS 26.4) and both fit.
        assert_eq!(build(&mac(36, (26, 4))), "gguf-ud-q4_k_xl-splash");
        assert_eq!(build(&mac(24, (26, 4))), "gguf-ud-iq3_m");
    }

    #[test]
    fn fits_what_a_small_mac_has() {
        let hardware = mac(2, AppleTier::Base, 8, (15, 0));
        let suggestions = suggest(&hardware, catalog());
        check(&suggestions);
        for choice in suggestions.iter().flat_map(|s| s.default.iter()) {
            assert!(choice.memory <= hardware.budget(Accel::Metal) || choice.streams);
        }
        // Splash needs macOS 26.4 and an M3 or later.
        assert!(
            choices(&hardware, catalog())
                .iter()
                .all(|c| c.engine.id != "splash")
        );
    }

    #[test]
    fn uses_the_graphics_card_or_the_processor() {
        let laptop = pc(
            Some(Gpu {
                name: "NVIDIA GeForce RTX 4060 Laptop GPU".into(),
                vendor: Vendor::Nvidia,
                vram: 8_000_000_000,
                unified: false,
                driver: Some(580),
            }),
            32,
        );
        let suggestions = suggest(&laptop, catalog());
        check(&suggestions);
        assert!(!suggestions.is_empty());
        for choice in suggestions.iter().flat_map(|s| s.default.iter()) {
            assert!(
                choice.platform.starts_with("linux-x64-"),
                "{}",
                choice.platform
            );
            assert_ne!(choice.engine.id, "rapid-mlx");
        }
        let cpu_only = suggest(&pc(None, 16), catalog());
        check(&cpu_only);
        assert!(
            !cpu_only.is_empty(),
            "a 16 GB laptop without a card runs something"
        );
    }

    #[allow(clippy::cast_precision_loss)]
    fn print(hardware: &Hardware) {
        println!("\n{}", hardware.summary());
        for s in suggest(hardware, catalog()) {
            println!("{}: {}", s.tier.label(), s.model.name);
            for (role, choice) in [("default", &s.default), ("specialized", &s.specialized)] {
                if let Some(c) = choice {
                    println!(
                        "  {role}: {} {} via {} ~{:.0} tok/s{}, {:.1} GB memory, {:.1} GB download",
                        c.build.quant,
                        c.build.format_label(),
                        c.engine.name,
                        c.tps,
                        if c.measured.is_some() {
                            " (measured)"
                        } else {
                            ""
                        },
                        c.memory as f64 / 1e9,
                        c.download as f64 / 1e9
                    );
                }
            }
        }
    }

    /// `cargo test -p local-models this_computer -- --ignored --nocapture` prints what this
    /// computer would be offered.
    #[test]
    #[ignore = "depends on the computer"]
    fn this_computer() {
        print(&crate::hardware::scan(&std::env::temp_dir(), None));
    }

    /// `cargo test -p local-models typical_computers -- --ignored --nocapture`: what typical
    /// computers would be offered, to look over after a catalog update.
    #[test]
    #[ignore = "prints for a person to read"]
    fn typical_computers() {
        print(&mac(2, AppleTier::Base, 8, (15, 0)));
        print(&mac(4, AppleTier::Base, 16, (26, 4)));
        print(&mac(3, AppleTier::Pro, 18, (26, 0)));
        print(&mac(4, AppleTier::Pro, 24, (26, 4)));
        print(&mac(4, AppleTier::Pro, 36, (26, 4)));
        print(&pc(Some(rtx_4090()), 64));
        print(&pc(
            Some(Gpu {
                name: "NVIDIA GeForce RTX 4060 Laptop GPU".into(),
                vendor: Vendor::Nvidia,
                vram: 8_000_000_000,
                unified: false,
                driver: Some(580),
            }),
            32,
        ));
        print(&pc(None, 16));
        print(&mac(4, AppleTier::Max, 128, (26, 4)));
        print(&spark());
    }

    fn rtx_4090() -> Gpu {
        Gpu {
            name: "NVIDIA GeForce RTX 4090".into(),
            vendor: Vendor::Nvidia,
            vram: 24 << 30,
            unified: false,
            driver: Some(580),
        }
    }

    /// DGX Spark: NVIDIA graphics sharing 128 GB with an ARM processor.
    fn spark() -> Hardware {
        Hardware {
            arm64: true,
            ..pc(
                Some(Gpu {
                    name: "NVIDIA GB10".into(),
                    vendor: Vendor::Nvidia,
                    vram: 128 << 30,
                    unified: true,
                    driver: Some(580),
                }),
                137,
            )
        }
    }

    /// No tier is a model weaker than Tiny's, and larger machines get larger models.
    #[test]
    fn tiers_scale_with_the_computer() {
        let computers = [
            mac(2, AppleTier::Base, 8, (15, 0)),
            mac(4, AppleTier::Pro, 36, (26, 4)),
            mac(4, AppleTier::Max, 128, (26, 4)),
            pc(None, 8),
            spark(),
        ];
        for hardware in &computers {
            let suggestions = suggest(hardware, catalog());
            check(&suggestions);
            let tiny = suggestions.first().unwrap();
            assert_eq!(tiny.tier, Tier::Tiny);
            for s in &suggestions[1..] {
                assert!(s.model.quality > tiny.model.quality, "{}", s.model.id);
                let way = s.default.as_ref().or(s.specialized.as_ref()).unwrap();
                assert!(
                    way.first_reply() <= s.tier.max_first_reply(),
                    "{}",
                    s.model.id
                );
            }
        }
        let most_capable = |hardware: &Hardware| {
            suggest(hardware, catalog())
                .into_iter()
                .find(|s| s.tier == Tier::Capable)
                .map(|s| s.model.quality)
                .unwrap()
        };
        let small = most_capable(&mac(4, AppleTier::Base, 16, (26, 4)));
        let large = most_capable(&mac(4, AppleTier::Max, 128, (26, 4)));
        assert!(large > small);
        assert!(most_capable(&spark()) > small);
    }

    /// A model larger than an 8 GB card runs with the rest in the system's memory, more slowly.
    #[test]
    fn keeps_what_does_not_fit_the_card_in_memory() {
        let laptop = pc(
            Some(Gpu {
                name: "NVIDIA GeForce RTX 4060 Laptop GPU".into(),
                vendor: Vendor::Nvidia,
                vram: 8_000_000_000,
                unified: false,
                driver: Some(580),
            }),
            32,
        );
        let all = choices(&laptop, catalog());
        let split = all
            .iter()
            .find(|c| c.offloaded > 0 && c.engine.id == "llama-cpp")
            .expect("an MoE split between the card and the memory");
        assert!(split.platform.ends_with("-cuda"), "{}", split.platform);
        assert!(split.memory > laptop.budget(Accel::Cuda));
        assert!(split.offloaded < split.memory);
        // Engines that fix the layers on the card do not split.
        assert!(
            all.iter()
                .all(|c| c.offloaded == 0 || c.engine.id == "llama-cpp")
        );
    }

    /// Even a small single-board computer can try Tiny.
    #[test]
    fn tiny_runs_almost_anywhere() {
        let pi = Hardware {
            arm64: true,
            ..pc(None, 8)
        };
        let suggestions = suggest(&pi, catalog());
        assert_eq!(suggestions.first().map(|s| s.tier), Some(Tier::Tiny));
        let windows_arm = Hardware {
            os: Os::Windows,
            arm64: true,
            cpu: "Snapdragon(R) X Elite".into(),
            ..pc(None, 16)
        };
        assert!(!suggest(&windows_arm, catalog()).is_empty());
    }

    #[test]
    fn tiny_is_a_small_model_on_any_computer() {
        let computers = [
            mac(2, AppleTier::Base, 8, (15, 0)),
            mac(4, AppleTier::Max, 64, (26, 4)),
            pc(None, 8),
            pc(None, 16),
        ];
        for hardware in &computers {
            let suggestions = suggest(hardware, catalog());
            check(&suggestions);
            let first = suggestions.first().expect("something runs");
            assert_eq!(first.tier, Tier::Tiny, "{}", hardware.summary());
            assert!(first.model.is_tiny(), "{}", first.model.id);
            // The best small model that runs, so the same on every computer here.
            let best_tiny = catalog()
                .models
                .iter()
                .filter(|model| model.is_tiny())
                .max_by_key(|model| model.quality)
                .unwrap();
            assert_eq!(first.model.id, best_tiny.id);
            assert!(suggestions[1..].iter().all(|s| s.tier != Tier::Tiny));
            // Light: the smallest download of it that runs here, engine included.
            let default = first.default.as_ref().unwrap();
            let smallest = choices(hardware, catalog())
                .iter()
                .filter(|c| c.model.id == first.model.id && c.is_easy())
                .map(|c| c.download)
                .min()
                .unwrap();
            assert_eq!(default.download, smallest, "{}", default.build.id);
        }
    }

    /// Qwen4's n-gram table fills a third of its file, but a token reads only a few rows of it:
    /// llama.cpp measures ~63 tok/s on a Spark, where reading it all would give ~32.
    #[test]
    fn lookup_tables_are_not_read_through() {
        let all = choices(&spark(), catalog());
        let qwen4 = all
            .iter()
            .find(|c| {
                c.model.id == "qwen4-35b-a3b"
                    && c.build.id == "gguf-ud-q4_k_m"
                    && c.engine.id == "llama-cpp"
            })
            .expect("Qwen4 at Q4 runs on a Spark");
        assert!(qwen4.model.table_params_b > 0.);
        assert!(qwen4.tps > 45., "{}", qwen4.tps);
        assert!(
            qwen4.memory + qwen4.build.table_size() / 2 < qwen4.build.size,
            "the table stays on the disk"
        );
    }

    /// An 8 GB RTX 4060 Laptop runs Qwen4 with its experts in the system's memory and a cache
    /// of those in use on the card, at about the 37 tok/s measured there.
    #[test]
    fn caches_the_experts_in_use_on_a_small_nvidia_card() {
        let laptop = pc(
            Some(Gpu {
                name: "NVIDIA GeForce RTX 4060 Laptop GPU".into(),
                vendor: Vendor::Nvidia,
                vram: 8_000_000_000,
                unified: false,
                driver: Some(580),
            }),
            64,
        );
        let all = choices(&laptop, catalog());
        let qwen4 = |build: &str| {
            all.iter()
                .find(|c| c.model.id == "qwen4-35b-a3b" && c.build.id == build)
                .unwrap_or_else(|| panic!("Qwen4 {build} runs on an 8 GB card"))
        };
        let q4 = qwen4("gguf-ud-q4_k_m");
        assert!(q4.platform.ends_with("-cuda"));
        let cache = q4.moe_cache.expect("a cache of experts on the card");
        assert!((1024..=3072).contains(&cache.mib), "{}", cache.mib);
        let without_mtp = q4.tps / q4.model.mtp_speedup;
        assert!((25. ..=50.).contains(&without_mtp), "{without_mtp}");
        // Not on a Mac, nor for a model that fits the card.
        assert!(all.iter().all(|c| c.moe_cache.is_none() || c.offloaded > 0));
        let mac = mac(4, AppleTier::Pro, 48, (26, 4));
        assert!(
            choices(&mac, catalog())
                .iter()
                .all(|c| c.moe_cache.is_none())
        );
    }

    /// Where Q4 runs, it is picked over the 3-bit builds, whose n-gram table file is larger.
    #[test]
    fn the_table_does_not_count_as_precision() {
        let suggestions = suggest(&mac(4, AppleTier::Max, 128, (26, 4)), catalog());
        let qwen4 = suggestions
            .iter()
            .find(|s| s.model.id == "qwen4-35b-a3b")
            .expect("Qwen4 on a 128 GB Mac");
        assert_eq!(qwen4.default.as_ref().unwrap().build.quant, "UD-Q4_K_M");
    }

    /// With the n-gram table on the disk, ISTA's smallest GSQ-RCO build fits a 24 GB Mac.
    #[test]
    fn small_qwen4_builds_fit_a_24_gb_mac() {
        let all = choices(&mac(4, AppleTier::Pro, 24, (26, 4)), catalog());
        let gsq = all
            .iter()
            .find(|c| c.model.id == "qwen4-35b-a3b" && c.build.id == "gguf-gsq-iq2_s")
            .expect("Qwen4 GSQ-RCO IQ2_S on a 24 GB Mac");
        assert!(gsq.memory < 17_000_000_000, "{}", gsq.memory);
    }

    #[test]
    fn nothing_on_too_little_memory() {
        assert!(suggest(&pc(None, 2), catalog()).is_empty());
    }
}
