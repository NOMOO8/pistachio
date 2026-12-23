# Image generation

The `generate_image` tool lets the model make pictures on this computer: in chats, in Code
sessions, or both. Nothing comes with the app and nothing is sent anywhere: you download a model
here, then turn the tool on in [Settings → Tools](tools.md).

See it in a minute:

<a class="video-card video-card-single" href="https://www.youtube.com/watch?v=P95B_Dh5fCk"><img src="https://i.ytimg.com/vi/P95B_Dh5fCk/maxresdefault.jpg" alt="Video: Pictures made by a model on your Mac, in your chats" loading="lazy"><span>Pictures made by a model on your Mac, in your chats (YouTube)</span></a>

## This computer

The page says what the pictures are made on (Apple silicon's graphics, an NVIDIA card with CUDA,
another graphics card with Vulkan, or the processor), and whether the engine is running. The
engine is [stable-diffusion.cpp](https://github.com/leejet/stable-diffusion.cpp) (MIT), from its
own release builds; it is downloaded with the first model.

**Scan local hardware** looks at this computer's processor, memory, graphics and free disk, as in
Add models → This device → Deploy new model; the button pulses until you press it once. The page
then lists what it found (**Scan again** looks once more) and marks how each model fits. It
remembers that you scanned, also after a restart. Nothing leaves this computer.

The builds need a recent system:

| Computer | Engine |
|---|---|
| Mac with Apple silicon, macOS 26 or newer | Metal |
| Mac with an Intel processor | The processor (slow: minutes a picture; Pistachio's own build) |
| Windows x64 with an NVIDIA card (driver 525 or newer) | CUDA 12 (about 1 GB with its runtime) |
| Windows x64 with another graphics card | Vulkan |
| Windows x64 without one | The processor (any x64 processor) |
| Linux x64 with glibc 2.43 or newer (Ubuntu 26.04) | Vulkan, or the processor |

Macs with Apple silicon on macOS 15 and older, older Linux systems and ARM Windows or Linux have
no build yet; the page says so. stable-diffusion.cpp publishes no build for Intel Macs, so
Pistachio builds the same version itself and downloads it from
[its own pre-release](https://github.com/seba2390/pistachio/releases/tag/image-engine-master-1154-3d0df00).

## Models

Four models, from one that runs on any computer to ones that want a graphics card or a Mac with
16 GB. Once you scanned this computer, the page marks the one suggested for it, and those that
would be slow or too large here.

| Tier | Model | Download | Picture | License |
|---|---|---|---|---|
| Tiny | SD-Turbo (Stability AI) | 5.2 GB | 512 × 512, 1 step | Stability AI Community License (free below US $1M yearly revenue) |
| Fast | FLUX.2 [klein] 4B (Black Forest Labs) | 5.3 GB | 1024 × 1024, 4 steps | Apache 2.0 |
| Balanced | Z-Image-Turbo 6B (Tongyi-MAI) | 6.7 GB | 1024 × 1024, 8 steps | Apache 2.0 |
| Most capable | FLUX.3 [klein] 5.6B (Black Forest Labs) | 6.3 GB | 1024 × 1024, 16 steps | FLUX Kommunity License (free for business below US $5M yearly revenue) |

SD-Turbo runs on the processor alone: on an M3 Pro a picture took about 9 seconds with the
graphics and 17 seconds on four processor cores, loading included. The others want a Mac with
16 GB, or a graphics card with 6 GB (Fast) or 8 GB (Balanced, Most capable) beside 16 GB of
memory. Most capable takes twice the steps of Balanced, so it is suggested from 32 GB on a Mac or
a 12 GB graphics card.

**Download** asks first and lists every file, its size and what it is for, with the engine when
it is missing. The download runs in the background, from pinned Hugging Face revisions and
GitHub releases, and every file is checked against its SHA-256. While it runs, the model's row
shows the progress (the engine's included), the speed and the time left; the × beside the bar
cancels it. A downloaded model can be chosen (**Use**) or removed. A model
that a better one took the place of is only listed if you have it; Pistachio offers to
[replace it](../general.md#updates) after an update. Everything goes to
`~/.pi/agent/pistachio/images/`.

## The tool

Turn `generate_image` on in [Settings → Tools](tools.md), under Chat, Code or both; it is off by
default. Turned on without a model, it offers one, with the one suggested for this computer
chosen.

While the tool is on and a model is there, Pistachio keeps the engine running on this computer
only (a free local port and a random key). The model's weights load with the first picture and
are dropped again after five minutes without one.

The model gives a prompt and a shape (square, portrait or landscape); in Code sessions it can also
give a path in the folder to save the PNG to. Otherwise pictures go to the `output` folder in
`~/.pi/agent/pistachio/images/`. In the conversation the picture forms step by step in a card in
the middle: it breathes while the engine draws, and each step's preview comes in pixelated and
sharpens, with a progress bar and **Stop** below. Stop drops the picture. A click on the card's line shows the prompt the model sent, in full,
with the shape and path it asked for. Click the finished
picture to open it in the [picture viewer](../general.md#the-conversation), which can also save a
copy anywhere. Models that read images are also shown the picture they made.
