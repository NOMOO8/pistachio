# pi & models

Which pi Pistachio runs, the model new sessions start with, and the models you have connected.

## pi

```{image} /_static/screenshots/pi-pi-light.webp
:class: shot only-light
:alt: The pi section
```

```{image} /_static/screenshots/pi-pi-dark.webp
:class: shot only-dark
:alt: The pi section
```

pi program
: The `pi` to run. Leave it empty to find pi on your `PATH`. The page shows the version it
  found. Used by new sessions. If `PISTACHIO_PI_BIN` is set, it takes precedence. When pi is not
  on the `PATH`, Pistachio fills this in with the one it finds, installs or is shown at startup
  (see [Finding pi](../general.md#finding-pi)).

## Startup model

```{image} /_static/screenshots/pi-startup-light.webp
:class: shot only-light
:alt: The Startup model section
```

```{image} /_static/screenshots/pi-startup-dark.webp
:class: shot only-dark
:alt: The Startup model section
```

The model and thinking level new sessions start with, or **Let pi choose**. They are saved in
pi's own `settings.json`, like `/settings` in the terminal, so the terminal pi uses them too.

## Connected models

```{image} /_static/screenshots/pi-connected-light.webp
:class: shot only-light
:alt: Connected models
```

```{image} /_static/screenshots/pi-connected-dark.webp
:class: shot only-dark
:alt: Connected models
```

The servers and API keys in `models.json` on this computer, grouped by where the models run:
**This device**, **Other devices** and **API connections**. Each shows whether its server
answers; click one to change it. A server on another device that is one of your saved SSH hosts
(its address and the host's name are the same device) shows instead whether the device answers
over SSH, and how many of its models run (**Online · 1 of 2 running**); opened, each model has a
light of its own for whether its server answers. The trash button removes it after asking: an API connection or
a server on another device is only removed from `models.json`, and so is a server on this device
that Pistachio did not set up (like Ollama). A model Pistachio downloaded and runs on this device
is also stopped and deleted, with its engine unless another local model uses it. Such a model
also has a play / stop button: play starts its engine and loads the model (the row says
**Starting…** until it answers), stop ends it; its files stay. Sign-ins made
with `/login` are not listed here.

**Add models…** (also **Add or change models…** in the model menu of the message box) starts
with two choices:

Locally hosted model
: Choose whether it runs on this device or another one. **Another device** lists your devices
  (your saved SSH hosts, and the devices servers in `models.json` run on) and also takes an
  address, like `192.168.1.89`. **Add device** below them saves another device as an SSH
  connection, as Add SSH connection does, and opens it. On this device (when pi runs here) there are two ways:
  **Attach to existing model** and **Deploy new model**. Attaching (and another device) looks
  for Ollama, LM Studio, llama.cpp, MLX, vLLM, Jan, Docker Model Runner, SGLang, Lemonade and
  KoboldCpp on their usual ports. Any other server is connected by its port or address;
  Pistachio finds out whether it speaks OpenAI's, Anthropic's or Gemini's API.

  Each choice opens a page of its own, and the back arrow returns to the one before.

  ```{image} /_static/screenshots/models-ways-light.webp
  :class: shot only-light
  :alt: Attach to existing model or Deploy new model, on this device
  ```

  ```{image} /_static/screenshots/models-ways-dark.webp
  :class: shot only-dark
  :alt: Attach to existing model or Deploy new model, on this device
  ```

  **Deploy new model** suggests models for this computer. **Scan local hardware** looks at the
  processor, the memory, the graphics, the free disk and the build tools, with a progress bar
  that says what it is looking at, and lists what it found; nothing leaves the computer. It
  knows NVIDIA cards (and DGX Spark, whose graphics share its memory), AMD cards and the graphics
  of AMD's Ryzen AI chips (Strix Halo), and how many graphics cores an Apple chip has. On a Mac
  with an Intel processor, models run on the processor (llama.cpp), so it suggests small ones.
  **Suggest models** then offers up to four: **Tiny**, the most capable small model (3B
  parameters or fewer, in its lightest download) that nearly any computer runs, then **Fast**,
  **Balanced** and **Most capable**, each faster and less capable than the next. A tier needs a
  model clearly better than Tiny, fast enough at writing and at reading an agent's first message
  (thousands of tokens of instructions and tools): one that isn't there is left out rather than
  filled with a weaker model, and a note above the suggestions says which tiers are left out and
  why (on the processor alone, often only Tiny and Most capable read an agent's first message
  quickly enough). A model larger than a graphics card's memory can still be
  suggested: llama.cpp keeps the rest (an MoE's experts first) in the system's memory, and the
  card says how it is split and that it is slower. On an NVIDIA card, a mixture of experts keeps
  all its experts in the system's memory and the card a cache of the ones in use, which is about
  twice as fast as a fixed split; if llama.cpp won't start that way, it starts without the
  cache. A model's n-gram lookup table (Qwen4's 20B) stays on the disk, where llama.cpp reads the
  rows each word needs, so it takes no memory. Each starts collapsed
  to its name and its **Download and run** button; the arrow along its bottom opens it. Opened,
  it says why it fits, its context, whether it takes images and whether it thinks (with the
  thinking levels pi offers for it), and shows the
  inference engine that runs it best here, the checkpoint and its quantization, the memory it
  takes and its speed here (measured or estimated); the engine and the checkpoint link to their
  pages. Each comes with a
  default engine that installs without any steps (llama.cpp, with CUDA on NVIDIA graphics and
  Vulkan on AMD's, also for ARM Linux and Windows on ARM; Rapid-MLX on Macs, Splash on newer
  Macs (an M3 or later with macOS 26.4; its download includes the draft model that makes it fast),
  BigMoeOnEdge for models larger than the memory) and, where one is clearly faster, a
  specialized engine that is built on this computer (ik_llama.cpp, TurboFieldfare). The **Download and
  run** button says how much it is; pressing it shows exactly what is downloaded (the engine and
  the model's files, linked to their pages, with their sizes and licenses) and asks first. While
  it downloads, the card shows the step and the percent, a progress bar, how much has arrived,
  the speed and the time left; the × beside the bar stops it at once. Without an internet connection the button says **No internet** and
  nothing is downloaded. Everything is pinned to a version and checked against its SHA-256, and
  kept in `~/.pi/agent/pistachio/local-models`. When an update of Pistachio comes with a newer
  engine, the models you have keep running on the one they have; the newer one is downloaded with
  the next model you install. Once it runs, the model is connected like any
  other server, under its name (Ternary Bonsai 2.5 27B, not `ternary-bonsai-2-27b`), set up so that the thinking levels of the message box reach it, and with the
  parsers its engine needs for that model's thinking and tool calls. It runs for this computer
  only, is started when a chat sends to it (the message box says so while it loads), and stops
  when Pistachio quits; one an earlier run left running, after a crash, is stopped at the next
  start.

  ```{image} /_static/screenshots/models-deploy-light.webp
  :class: shot only-light
  :alt: The hardware this device has and the four models suggested for it
  ```

  ```{image} /_static/screenshots/models-deploy-dark.webp
  :class: shot only-dark
  :alt: The hardware this device has and the four models suggested for it
  ```

  ```{image} /_static/screenshots/models-suggestion-light.webp
  :class: shot only-light
  :alt: A suggested model opened: its engine, quantization, memory, speed, context and thinking
  ```

  ```{image} /_static/screenshots/models-suggestion-dark.webp
  :class: shot only-dark
  :alt: A suggested model opened: its engine, quantization, memory, speed, context and thinking
  ```

  **Deploy new model on another device.** A device that is one of your saved SSH hosts has a
  **Deploy new model** button at the bottom of its page: the page of the server that runs there
  (also opened from Settings → pi & models), or, when none does yet, the device's own page.
  It works as on this device, over SSH: the scan looks at that device (Linux or a Mac with Apple
  silicon; it needs `curl` and `tar` there), the suggestions are for its hardware, and the model
  is downloaded, checked and run there, in `~/.pistachio/local-models` on the device. Only
  engines that come ready-made are used there (llama.cpp, BigMoeOnEdge, Splash), not the ones
  built from source or installed with Python. The model keeps running on the device when
  Pistachio quits, until the device restarts (**Deploy new model** again shows **Run** to start
  it), and listens on the device's network: pi reaches it at the device's address, and so can
  anyone on your network. Once it answers it is added to pi straight away: to the server that
  runs on the device, with an address of its own, or as a new server named after the device.
  A model deployed this way has **Delete from** the device in its details (the arrow beside
  it): after asking, it stops the model, deletes its model and engine on the device (the engine
  stays while another model there uses it) and removes it from pi. Models you only connected
  to have no such button.

  On a Linux device, the scan also lists its graphics cards. When it has one that isn't used,
  a note under what it found says why: an NVIDIA card whose driver isn't installed, or doesn't
  answer (`nvidia-smi` fails, often after a driver update without a restart), with what to do;
  or graphics other than NVIDIA's, which aren't used on another device. When a model doesn't
  start there, the box says why in plain words, from the end of the engine's log (**Copy
  engine log** copies it). If its port is taken by another program, Pistachio moves it to a
  free port and starts it again by itself.

API provider model
: pi's own providers (Anthropic, OpenAI, Google Gemini, OpenRouter and more). Paste an API key
  (or `$NAME` for an environment variable, or `!command`), which is checked with the provider
  where it allows that, or sign in. All the provider's models then appear in the model menu.
  **More providers** also has TokenRouter, which pi does not know: after its key (**Get a key**
  opens the page that makes one), you tick its models as for a server. TokenRouter lists only its
  models' names, so Pistachio fills in what it knows of them from public model lists (their
  context, longest answer, pictures and thinking levels), and DeepSeek's models get DeepSeek's
  own way of turning thinking off. Other thinking models there show no **off**: nothing known
  turns their thinking off on TokenRouter.

For a server, Pistachio asks which models it has and you tick the ones to add. Their context
size, longest answer, and whether they think or see pictures are filled in as far as the server
says, and can be changed. pi always keeps 4,096 tokens of the context free, so a context of
4,096 or less leaves no room for an answer and can't be saved; below 8,192 a warning says that
answers may be cut short. A model can be tested with a short message before it is added, and
added by its ID when the server has no list. When an online service lists no models for your key,
the key may be limited to certain models (every other one is then refused, often with
"Forbidden"): Pistachio says so, and the key's settings where you made it decide.

When a thinking model is added from a server on this device or your network, Pistachio checks
how its server takes thinking levels, in a few seconds (an online service gets no requests you
didn't ask for: TokenRouter's models get the levels described above, others pi's own): servers
differ (and so do their versions) in how they are asked to think, and a model's template decides which efforts change anything. vLLM
shows the prompt it builds for each way of asking, llama.cpp lists the efforts its template
knows, and one short reply with thinking off shows whether off really stops it. The levels of
the message box are set up from what it finds; levels that do the same thing show as one. A
model that thinks a little at any effort, or can't stop, shows **lowest** instead of **off**.
**Test** ticks **Thinks before it answers** when the model's reply thinks.

When a reply runs out of room (it reaches the model's longest answer, often while thinking hard
before writing a long file), the reply says so in yellow: its text stops mid-way, or pi doesn't
run the tool call it was writing. For a model on a server, **Raise the longest answer…** opens
that model's fields here, with the cursor in **Longest answer, in tokens**; raise it (for example
to 16,384), save, and ask again. A provider pi knows has no such field: the note suggests asking
for less at a time, or a lower thinking level.

**Edit models.json…** opens the file as text, with validation. The previous version is kept as
`models.json.bak-pistachio`.

pi reads `models.json` only when it starts, so after a change it restarts on the same session
(after the current turn) and selects the new model. In a session on an SSH host, the models are
still the ones on this computer (see [SSH connections](ssh-connections.md#models-on-ssh-hosts)).
