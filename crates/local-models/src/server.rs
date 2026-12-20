//! Running a setup's engine with its model, for this computer only.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::fs;
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::catalog::{Catalog, Engine, Format, Install, MoeCache};
use crate::install::{model_dir, model_installed, runnable_engine};
use crate::setups::Setup;

/// The engine whose parsers are looked up for each model ([`rapid_mlx_parsers`]).
const RAPID_MLX: &str = "rapid-mlx";

/// Asks Rapid-MLX which tool-call and reasoning parsers the model of `repo` needs, as arguments
/// that override the launch's `--tool-call-parser auto`.
///
/// Rapid-MLX keeps them per model, by its Hugging Face repository; served from a folder of
/// ours it finds none for most models (Qwen3.5, Qwen3.6, MiniCPM5): their thinking then
/// arrives as reply text, and their tool calls as text instead of calls.
fn rapid_mlx_parsers(python: &Path, site: &Path, repo: &str) -> Vec<String> {
    const LOOKUP: &str = "import sys\n\
        from rapid_mlx.model_auto_config import detect_model_config\n\
        c = detect_model_config(sys.argv[1])\n\
        print((c and c.tool_call_parser) or '', (c and c.reasoning_parser) or '')";
    let output = platform::command(python)
        .args(["-c", LOOKUP, repo])
        .env("PYTHONPATH", site)
        .env("PYTHONNOUSERSITE", "1")
        .env("HF_HUB_OFFLINE", "1")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    parser_args(&String::from_utf8_lossy(&output.stdout))
}

/// The arguments for the parsers the lookup printed (`<tool parser> <reasoning parser>`, each
/// possibly empty).
fn parser_args(printed: &str) -> Vec<String> {
    let line = printed.lines().last().unwrap_or_default();
    let mut words = line.split(' ');
    let tool = words.next().unwrap_or_default().trim();
    let reasoning = words.next().unwrap_or_default().trim();
    let valid = |name: &str| {
        name.starts_with(|c: char| c.is_ascii_alphanumeric())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    let mut args = Vec::new();
    if valid(tool) {
        args.extend(["--tool-call-parser".to_owned(), tool.to_owned()]);
    }
    if valid(reasoning) {
        args.extend(["--reasoning-parser".to_owned(), reasoning.to_owned()]);
    }
    args
}

/// Loading a large model from a slow disk takes a while.
const START_TIMEOUT: Duration = Duration::from_secs(600);
const LOG_LINES: usize = 30;

/// A running engine; dropping it stops it.
#[derive(Debug)]
pub struct Server {
    child: Child,
    port: u16,
    pid_file: PathBuf,
}

impl Server {
    /// Starts `setup` and waits until it answers. Blocks (up to minutes, while it loads).
    /// `path` is the `PATH` it runs with.
    pub fn start(
        root: &Path,
        catalog: &Catalog,
        setup: &Setup,
        path: Option<&OsStr>,
    ) -> Result<Self, String> {
        let engine = catalog
            .engine(&setup.engine)
            .ok_or("its engine is no longer in the catalog")?;
        let model = catalog
            .model(&setup.model)
            .ok_or("its model is no longer in the catalog")?;
        let build = model
            .build(&setup.build)
            .ok_or("its build is no longer in the catalog")?;
        let (engine_dir, binary) =
            runnable_engine(root, engine).ok_or("its engine is not installed")?;
        if !model_installed(root, model, build) {
            return Err("its model is not downloaded".into());
        }
        let models = model_dir(root, model, build);
        let model_file = build.model_file().map(|file| models.join(&file.name));
        let model_path = match build.format {
            Format::Gturbo => models.join("model.gturbo"),
            _ => models.clone(),
        };
        let fill = |arg: &str| -> String {
            arg.replace("{bin}", &binary.to_string_lossy())
                .replace(
                    "{python}",
                    &python_env::python_in(&binary).to_string_lossy(),
                )
                .replace(
                    "{model}",
                    &model_file
                        .as_deref()
                        .unwrap_or(&model_path)
                        .to_string_lossy(),
                )
                .replace("{model_dir}", &model_path.to_string_lossy())
                .replace("{upstream}", &build.repo)
                .replace("{id}", &model.id)
                .replace("{port}", &setup.port.to_string())
                .replace("{ctx}", &setup.context.to_string())
        };
        let parsers = if engine.id == RAPID_MLX {
            let python = python_env::python_in(&binary);
            rapid_mlx_parsers(&python, &engine_dir.join("site"), &build.repo)
        } else {
            Vec::new()
        };
        let args = |cache: Option<MoeCache>| -> Vec<String> {
            model
                .launch(engine, build, cache)
                .into_iter()
                .map(|arg| cache.map_or_else(|| fill(arg), |cache| cache.fill(&fill(arg))))
                .chain(parsers.iter().cloned())
                .collect()
        };
        let cache = setup
            .moe_cache()
            .filter(|_| !engine.moe_cache_args.is_empty());
        match Self::spawn(root, engine, &engine_dir, setup, &args(cache), path) {
            // The cache of experts is new in llama.cpp: without it the model still runs.
            Err(_) if cache.is_some() => {
                Self::spawn(root, engine, &engine_dir, setup, &args(None), path)
            }
            started => started,
        }
    }

    fn spawn(
        root: &Path,
        engine: &Engine,
        engine_dir: &Path,
        setup: &Setup,
        args: &[String],
        path: Option<&OsStr>,
    ) -> Result<Self, String> {
        let (program, rest) = args.split_first().ok_or("the engine has no command")?;
        let mut command = platform::command(program);
        command
            .args(rest)
            .current_dir(engine_dir)
            .env("HF_HUB_OFFLINE", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        if let Some(path) = path {
            command.env("PATH", path);
        }
        if let Install::Python { .. } = engine.install {
            command
                .env("PYTHONPATH", engine_dir.join("site"))
                .env("PYTHONNOUSERSITE", "1");
        }
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let pid_file = root.join("run").join(format!("{}.pid", setup.port));
        stop_leftover(&pid_file);
        Self::run(command, setup.port, &engine.health, pid_file)
    }

    fn run(
        mut command: Command,
        port: u16,
        health: &str,
        pid_file: PathBuf,
    ) -> Result<Self, String> {
        let mut child = command.spawn().map_err(|e| e.to_string())?;
        if let Some(dir) = pid_file.parent() {
            let _ = fs::create_dir_all(dir);
        }
        // The engine's and the app's: an engine whose parent is no longer the app lost it.
        let _ = fs::write(&pid_file, format!("{} {}", child.id(), std::process::id()));
        let log = Arc::new(Mutex::new(VecDeque::new()));
        let stderr = child.stderr.take().expect("stderr is piped");
        let lines = Arc::clone(&log);
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let mut lines = lines.lock().unwrap_or_else(PoisonError::into_inner);
                if lines.len() == LOG_LINES {
                    lines.pop_front();
                }
                lines.push_back(line);
            }
        });
        // From here on an early return stops it.
        let mut server = Self {
            child,
            port,
            pid_file,
        };
        let deadline = Instant::now() + START_TIMEOUT;
        while !answers(port, health) {
            let ended = server.child.try_wait().map_err(|e| e.to_string())?;
            if ended.is_some() || Instant::now() > deadline {
                let log = log.lock().unwrap_or_else(PoisonError::into_inner);
                let last = log.iter().rev().find(|line| !line.trim().is_empty());
                return Err(match (last, ended) {
                    (Some(line), _) => line.trim().to_owned(),
                    (None, Some(status)) => format!("it stopped ({status})"),
                    (None, None) => "it does not answer".into(),
                });
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Ok(server)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        stop_group(self.child.id());
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_file(&self.pid_file);
    }
}

/// Stops an engine an earlier run left behind (the app ended without stopping it), so its port
/// is free again.
fn stop_leftover(pid_file: &Path) {
    let Some((pid, _)) = read_pid_file(pid_file) else {
        return;
    };
    stop_group_for_good(pid);
    let _ = fs::remove_file(pid_file);
}

/// Stops the engines an earlier run of the app left running (it crashed, or was killed), so they
/// don't hold their memory until the same model is used again. Only engines that lost their
/// app (their parent is now `init`/`launchd`) and run a program from `root` are stopped: never
/// one another instance of the app runs, nor a process that took over an old id.
pub fn stop_orphans(root: &Path) {
    stop_orphans_of(root, std::process::id());
}

fn stop_orphans_of(root: &Path, this_app: u32) {
    let Ok(entries) = fs::read_dir(root.join("run")) else {
        return;
    };
    for entry in entries.flatten() {
        let pid_file = entry.path();
        if pid_file.extension() != Some(OsStr::new("pid")) {
            continue;
        }
        let Some((pid, app)) = read_pid_file(&pid_file) else {
            let _ = fs::remove_file(&pid_file);
            continue;
        };
        let Some((parent, command)) = process(pid) else {
            if cfg!(unix) {
                let _ = fs::remove_file(&pid_file);
            }
            continue;
        };
        // Its app is gone: it was adopted (by `init`, or a subreaper on Linux).
        let lost = match app {
            Some(app) => parent != app && app != this_app,
            None => parent == 1,
        };
        if lost && command.contains(&*root.to_string_lossy()) {
            stop_group_for_good(pid);
            let _ = fs::remove_file(&pid_file);
        }
    }
}

/// The engine's process id in `pid_file`, and the app's that started it (missing in files from
/// before it was kept).
fn read_pid_file(pid_file: &Path) -> Option<(u32, Option<u32>)> {
    let text = fs::read_to_string(pid_file).ok()?;
    let mut ids = text.split_whitespace().map(str::parse::<u32>);
    let pid = ids.next()?.ok()?;
    Some((pid, ids.next().and_then(Result::ok)))
}

/// A running process's parent and command line.
fn process(pid: u32) -> Option<(u32, String)> {
    if !cfg!(unix) {
        return None;
    }
    let output = Command::new("ps")
        .args(["-o", "ppid=,command=", "-p", &pid.to_string()])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let (parent, command) = text.trim().split_once(char::is_whitespace)?;
    Some((parent.trim().parse().ok()?, command.trim().to_owned()))
}

/// Asks the process group an engine started (it may have started more processes) to end.
fn stop_group(pid: u32) {
    if cfg!(unix) {
        let _ = Command::new("kill")
            .args(["-TERM", &format!("-{pid}")])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// How long an engine left behind gets to end by itself before it is killed.
const STOP_GRACE: Duration = Duration::from_secs(3);

/// Stops an engine's process group that no app waits for: asks it to end, and kills it if it
/// hasn't after [`STOP_GRACE`] (Rapid-MLX that lost its app ignores the request).
fn stop_group_for_good(pid: u32) {
    if !cfg!(unix) {
        return;
    }
    stop_group(pid);
    let deadline = Instant::now() + STOP_GRACE;
    while signal(pid, "-0") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    if signal(pid, "-0") {
        let _ = Command::new("kill")
            .args(["-KILL", &format!("-{pid}")])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Sends `signal` (`-0`: none, only whether it runs) to process `pid`; whether it was sent.
fn signal(pid: u32, signal: &str) -> bool {
    Command::new("kill")
        .args([signal, &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Whether the engine on `port` answers `health` with success.
pub fn answers(port: u16, health: &str) -> bool {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(2)))
        .proxy(None)
        .build()
        .new_agent();
    agent
        .get(format!("http://127.0.0.1:{port}{health}"))
        .call()
        .is_ok()
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use crate::install::engine_dir;

    /// Starts a stand-in engine from `root` in its own process group, with its pid file.
    fn engine(root: &Path, port: u16, app: u32) -> Child {
        let script = root.join("engines").join("engine.sh");
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        fs::write(&script, "while :; do sleep 1; done\n").unwrap();
        let mut command = Command::new("sh");
        command.arg(&script);
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let child = command.spawn().unwrap();
        fs::create_dir_all(root.join("run")).unwrap();
        fs::write(
            root.join("run").join(format!("{port}.pid")),
            format!("{} {app}", child.id()),
        )
        .unwrap();
        child
    }

    /// An engine that refuses the cache of experts (llama.cpp without a CUDA card refuses it)
    /// is started again without it.
    #[test]
    fn starts_without_the_cache_of_experts_when_it_fails_with_it() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let catalog = crate::catalog::catalog();
        let model = catalog.model("qwen4-35b-a3b").unwrap();
        let build = model.build("gguf-gsq-iq2_s").unwrap();
        let engine = catalog.engine("llama-cpp").unwrap();
        // The engine: answers /health with python's file server, unless given the cache.
        let dir = engine_dir(root, engine);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(".installed"),
            r#"{"version": "test", "binary": "engine.sh"}"#,
        )
        .unwrap();
        fs::write(dir.join("health"), "ok").unwrap();
        let args = root.join("args");
        fs::write(
            dir.join("engine.sh"),
            format!(
                "#!/bin/sh\necho \"$@\" >> '{}'\ncase \"$*\" in *moe-cache*) echo 'MoE cache requires a GPU backend' >&2; exit 1;; esac\n\
                 while [ \"$1\" != --port ]; do shift; done\nexec python3 -m http.server \"$2\" --bind 127.0.0.1\n",
                args.display()
            ),
        )
        .unwrap();
        crate::install::make_executable(&dir.join("engine.sh")).unwrap();
        // The model's files, empty but of their size.
        let models = model_dir(root, model, build);
        for file in &build.files {
            let path = models.join(&file.name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::File::create(&path).unwrap().set_len(file.size).unwrap();
        }
        fs::write(models.join(".installed"), "").unwrap();
        let setup = Setup {
            model: model.id.clone(),
            build: build.id.clone(),
            engine: engine.id.clone(),
            port: crate::setups::free_port(&[]).unwrap(),
            context: 4096,
            moe_cache_mib: Some(2048),
        };
        let server = Server::start(root, catalog, &setup, None).unwrap();
        assert!(answers(server.port(), &engine.health));
        let runs = fs::read_to_string(&args).unwrap();
        let runs: Vec<&str> = runs.lines().collect();
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert!(runs[0].contains("--moe-cache-mib 2048 --fit-target 3072"));
        assert!(!runs[1].contains("moe-cache"));
        assert!(
            runs[1].contains("--ple ") && runs[1].contains("/ngram/Qwen4-35B-A3B-ngram-Q8_0.gguf")
        );
        assert!(runs[1].contains("IQ2_S-00001-of-00002.gguf"));
    }

    #[test]
    fn parsers_the_lookup_found_become_arguments() {
        assert_eq!(
            parser_args("minicpm qwen3\n"),
            [
                "--tool-call-parser",
                "minicpm",
                "--reasoning-parser",
                "qwen3"
            ]
        );
        assert_eq!(parser_args(" qwen3\n"), ["--reasoning-parser", "qwen3"]);
        assert_eq!(parser_args(" \n"), Vec::<String>::new());
        assert_eq!(parser_args(""), Vec::<String>::new());
        assert_eq!(parser_args("--evil x\n"), ["--reasoning-parser", "x"]);
        assert_eq!(parser_args("a;rm b\n"), ["--reasoning-parser", "b"]);
    }

    #[test]
    fn engines_whose_app_is_gone_are_stopped() {
        let root = tempfile::tempdir().unwrap();
        let this = std::process::id();
        // Started by an app that ended: its parent is no longer that app.
        let mut orphan = engine(root.path(), 1, u32::MAX);
        // Another instance's (here: this process is that instance).
        let mut kept = engine(root.path(), 2, this);
        stop_orphans_of(root.path(), u32::MAX - 1);
        let deadline = Instant::now() + Duration::from_secs(5);
        while orphan.try_wait().unwrap().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            orphan.try_wait().unwrap().is_some(),
            "the orphan was stopped"
        );
        assert!(!root.path().join("run/1.pid").exists());
        assert!(
            kept.try_wait().unwrap().is_none(),
            "another app's engine runs on"
        );
        assert!(root.path().join("run/2.pid").exists());
        stop_group(kept.id());
        let _ = kept.wait();
    }
}
