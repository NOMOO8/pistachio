//! Pistachio: a lean desktop GUI for the pi coding agent.
//!
//! The GUI is a pure view over `pi --mode rpc`: every agent behaviour comes from pi
//! itself; this binary only renders pi's event stream and forwards user input.

// A GUI app: no console window on Windows. (Pipes still work, e.g. for ssh's askpass.)
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod chat;
mod demo;
mod hosts;
mod imaging;
mod models;
mod naming;
mod panels;
mod pi;
mod projects;
mod settings;
mod sidebar;
mod skills;
mod stt;
mod ui;
mod window;

use gpui_kit::*;

fn main() {
    // Started by the deep search pi extension to run a web tool: do it and exit, no UI.
    if let Some(code) = deepsearch::cli::run_if_requested() {
        std::process::exit(code);
    }
    // Started by the chats' python tool to run the model's code in Monty.
    if let Some(code) = python_tool::cli::run_if_requested() {
        std::process::exit(code);
    }
    // Started by a chat, or by the pi extension of Code sessions, to read a document.
    if let Some(code) = documents::cli::run_if_requested() {
        std::process::exit(code);
    }
    // Started by the sandbox's pi extension (or the Security settings) to run a command in the
    // sandbox, or to say what it allows.
    if let Some(code) = sandbox::cli::run_if_requested() {
        std::process::exit(code);
    }
    // Started as the file server of shared projects on this device (projects::hosted).
    if let Some(code) = fileshare::cli::run_if_requested() {
        std::process::exit(code);
    }
    // Started by ssh as its askpass program (a password or passphrase prompt): hand the
    // question to the running app and exit, before any UI starts.
    if let Some(code) = remote::askpass::run_client_if_requested() {
        std::process::exit(code);
    }
    // A crash of any kind (a panic, a crash in native code, an abort, a freeze that was
    // force-quit) leaves a report that the next start offers to send (helper modes above have
    // hooks of their own). stderr goes to a file unless it is a terminal.
    let stderr_is_file = app::crash::init();
    // After the helper modes above: those runs are child processes of the app and must not
    // touch its PISTACHIO_PERF file.
    app::perf::init();
    // stderr as before, and the log file (held back until the setting below is read).
    app::logfile::init(stderr_is_file);
    // Runs before this one that crashed in native code or froze become reports, with the log's
    // last lines from before this run writes any.
    app::crash::collect_last_run();
    // Settings saved before the rename from PI-gui move to the new folder, once.
    if let Some(agent) = pi_sessions::agent_dir()
        && let Err(error) = pi_sessions::migrate_legacy_app_dir(&agent)
    {
        log::warn!("could not move settings from the PI-gui folder: {error}");
    }
    let settings = app::settings::AppSettings::load(app::settings::AppSettings::path().as_deref());
    app::logfile::set_enabled(settings.keep_log);

    // Probing the login shell takes ~50–500 ms depending on the user's shell setup. Nothing
    // needs it until the first pi or terminal starts, so it runs in the background and
    // startup never waits for it.
    let child_env = shell_env::ChildEnv::probe();

    let app = application().with_assets(app::assets::AppAssets);
    app.on_reopen(window::reopen);
    // Addresses Pistachio is asked to open (an invitation's `pistachio://join?...`): on macOS
    // from the system, elsewhere from the command line.
    let (urls_tx, urls_rx) = async_channel::unbounded::<String>();
    let args_tx = urls_tx.clone();
    app.on_open_urls(move |urls| {
        for url in urls {
            let _ = urls_tx.try_send(url);
        }
    });
    let links: Vec<String> = std::env::args()
        .skip(1)
        .filter(|arg| arg.starts_with("pistachio://"))
        .collect();
    // Windows and Linux start a new Pistachio for a link: hand it to the one running, if any.
    let app_dir = pi_sessions::app_dir();
    if !cfg!(target_os = "macos")
        && !links.is_empty()
        && app_dir
            .as_deref()
            .is_some_and(|dir| app::single_instance::hand_over(dir, &links))
    {
        std::process::exit(0);
    }
    if !cfg!(target_os = "macos")
        && let Some(dir) = &app_dir
    {
        let tx = args_tx.clone();
        if let Err(error) = app::single_instance::listen(dir, move |link| {
            let _ = tx.try_send(link);
        }) {
            log::warn!("links opened later will start another Pistachio: {error}");
        }
    }
    for link in links {
        let _ = args_tx.try_send(link);
    }
    app.run(move |cx| {
        app::perf::phase("app_run");
        let config = app::config::AppConfig::detect(child_env);
        // The proxy that lets sandboxed commands reach the sites the user allowed. It waits
        // on its sockets and costs nothing until a command connects.
        if sandbox::SUPPORTED
            && let Err(error) = sandbox::proxy::start(&config.sandbox_dir)
        {
            log::warn!("a limited network for sandboxed commands is unavailable: {error}");
        }
        // The app's own git, not one a command put in a folder it may change.
        if sandbox::SUPPORTED
            && let Some(path) = sandbox::outside::path()
        {
            workspace::git::use_path(path);
        }
        init(cx);
        app::perf::phase("gpui_kit_init");
        widgets::i18n::apply(settings.ui_language);
        cx.set_global(settings);
        // A clean quit says so: a log that ends without it ended in a crash or a kill.
        cx.on_app_quit(|_| async {
            app::crash::quit();
            log::info!("Pistachio quit");
            app::logfile::flush(std::time::Duration::from_millis(300));
        })
        .detach();
        app::crash::watch(cx);
        app::crash::crash_test(cx);
        app::theme::init(cx);
        ui::syntax::init();
        stt::init(cx);
        naming::init(cx);
        app::settings::init_text_size(cx);
        app::actions::init(cx);
        cx.set_global(config);
        pi::search_server::init(cx);
        models::local::init(cx);
        imaging::init(cx);
        window::replace_models::init(cx);
        app::settings::apply_pi_program(cx);
        cx.set_global(projects::Projects::load());
        projects::shared::init(cx);
        projects::files::init(cx);
        cx.set_global(app::ui_state::UiState::load(
            app::ui_state::UiState::path().as_deref(),
        ));
        cx.set_global(pi::recall::Recall::load(
            pi::recall::Recall::path().as_deref(),
        ));
        cx.set_global(models::thinking_notes::ThinkingNotes::load(
            models::thinking_notes::ThinkingNotes::path().as_deref(),
        ));
        cx.set_global(pi::token_rates::TokenRates::load(
            pi::token_rates::TokenRates::path().as_deref(),
        ));
        window::init(cx);
        app::perf::phase("app_init");
        window::open_main_window(cx);
        app::perf::phase("window_opened");
        cx.spawn(async move |cx| {
            while let Ok(url) = urls_rx.recv().await {
                cx.update(|cx| {
                    cx.activate(true);
                    projects::shared::open_url(cx, &url);
                });
            }
        })
        .detach();
        // Scripted checks (`PISTACHIO_BACKGROUND=1`) open behind the app in front, so they take
        // no focus from someone working.
        if std::env::var_os("PISTACHIO_BACKGROUND").is_none() {
            cx.activate(true);
        }
    });
}
