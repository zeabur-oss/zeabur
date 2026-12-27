//! The person's own terminal app, in which every terminal of a cluster window opens.
//!
//! The local service builds the arguments of `kubectl` and calls [`Own`]; no window can. On macOS
//! and Linux the terminal runs a private script ([`script`]) that holds the arguments, each quoted,
//! so no terminal app has its own way to split them. The script deletes itself first.
//!
//! | System | The system's default | A chosen app |
//! |---|---|---|
//! | macOS | `open <script>`: the app that opens `.command` files | `open -b <bundle id> <script>` |
//! | Linux | `xdg-terminal-exec` [xdg-terminal-exec], else Debian's `x-terminal-emulator`, else the first known app on `PATH` | its own command, see [`apps`] |
//! | Windows | `kubectl` with a new console, which Windows opens in the default terminal of its settings [windows-terminal-default] | none: Windows has that setting |
//!
//! Only apps that say they open `.command` files are listed for macOS, each read in the app's own
//! `Info.plist`; Alacritty and Rio do not.
//!
//! [xdg-terminal-exec]: https://github.com/Vladimir-csp/xdg-terminal-exec
//! [windows-terminal-default]: https://learn.microsoft.com/en-us/windows/terminal/install#set-your-default-terminal-application

use std::ffi::OsStr;
use std::path::PathBuf;
#[cfg(any(target_os = "linux", all(unix, test)))]
use std::process::Child;
use std::process::{Command, Stdio};
use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(any(target_os = "linux", all(unix, test)))]
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Manager as _, State};
use zeabur_local::own_terminal::{App as OwnApp, AppError, Output};

use crate::App;
use crate::env::ChildEnv;

/// A terminal app that Zeabur Desktop knows how to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Known {
    /// What `settings.json` holds: the bundle identifier on macOS, the program on Linux.
    id: &'static str,
    name: &'static str,
    /// Linux: what comes between the program and the command it runs.
    before: &'static [&'static str],
}

#[cfg(unix)]
const fn known(id: &'static str, name: &'static str, before: &'static [&'static str]) -> Known {
    Known { id, name, before }
}

/// The apps for macOS.
#[cfg(target_os = "macos")]
const KNOWN: &[Known] = &[
    known("com.apple.Terminal", "Terminal", &[]),
    known("com.googlecode.iterm2", "iTerm2", &[]),
    known("com.mitchellh.ghostty", "Ghostty", &[]),
    known("com.github.wez.wezterm", "WezTerm", &[]),
    known("net.kovidgoyal.kitty", "kitty", &[]),
];

/// The apps for Linux. What each takes before a command comes from its own manual page.
#[cfg(target_os = "linux")]
const KNOWN: &[Known] = &[
    known("ptyxis", "Ptyxis", &["--"]),
    known("gnome-terminal", "GNOME Terminal", &["--"]),
    known("konsole", "Konsole", &["-e"]),
    known("xfce4-terminal", "Xfce Terminal", &["-x"]),
    known("ghostty", "Ghostty", &["-e"]),
    known("alacritty", "Alacritty", &["-e"]),
    known("kitty", "kitty", &[]),
    known("wezterm", "WezTerm", &["start", "--"]),
    known("foot", "foot", &[]),
    known("xterm", "xterm", &["-e"]),
];

#[cfg(windows)]
const KNOWN: &[Known] = &[];

/// A terminal app in the settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TerminalView {
    id: String,
    name: String,
    /// The person chose it, and it is not installed any more.
    missing: bool,
}

/// What the settings show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Terminals {
    /// The chosen app's `id`; `None` for the system's default.
    chosen: Option<String>,
    /// The apps to choose from. Empty where the system's own setting decides.
    apps: Vec<TerminalView>,
}

/// The name of the app `id`.
fn name(id: &str) -> String {
    KNOWN
        .iter()
        .find(|app| app.id == id)
        .map_or_else(|| id.to_owned(), |app| app.name.to_owned())
}

/// The installed apps, and `chosen` when it is gone.
fn view(chosen: Option<String>, installed: impl Fn(&Known) -> bool) -> Terminals {
    let mut apps: Vec<_> = KNOWN
        .iter()
        .filter(|app| installed(app))
        .map(|app| TerminalView {
            id: app.id.to_owned(),
            name: app.name.to_owned(),
            missing: false,
        })
        .collect();
    if let Some(id) = &chosen
        && !apps.iter().any(|app| app.id == *id)
    {
        apps.push(TerminalView {
            id: id.clone(),
            name: name(id),
            missing: true,
        });
    }
    Terminals { chosen, apps }
}

fn environment(app: &App) -> ChildEnv {
    app.env
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

fn chosen(app: &App) -> Option<String> {
    app.saved
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .terminal
        .clone()
}

/// The terminal apps to choose from.
#[tauri::command]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri passes a command's arguments by value"
)]
pub(crate) fn terminals(app: State<'_, App>) -> Terminals {
    let env = environment(&app);
    view(chosen(&app), |known| installed(known, &env))
}

/// Chooses the app `id`, or the system's default.
#[tauri::command]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri passes a command's arguments by value"
)]
pub(crate) fn choose_terminal(app: State<'_, App>, id: Option<String>) -> Result<(), String> {
    if let Some(id) = &id
        && !KNOWN.iter().any(|known| known.id == id)
    {
        return Err(format!("Zeabur does not know the terminal app {id}."));
    }
    app.update(|saved| saved.terminal = id)
}

/// The settings that the menu asked for and the chooser has not opened yet.
#[derive(Debug, Default)]
pub(crate) struct SettingsRequest(AtomicBool);

/// The menu's Settings: the chooser opens them. The request waits until the chooser takes it,
/// since a chooser opened just now has no listener yet.
#[cfg(target_os = "macos")]
pub(crate) fn settings_from_menu(app: &AppHandle) {
    use tauri::Emitter as _;

    use crate::{chrome, output};
    app.state::<SettingsRequest>()
        .0
        .store(true, Ordering::SeqCst);
    if let Err(err) =
        chrome::show_chooser(app).and_then(|()| app.emit_to(chrome::CHOOSER, "open-settings", ()))
    {
        output::warn(&format!("cannot open the settings: {err}"));
    }
}

/// Whether the menu asked for the settings since the chooser last asked.
#[tauri::command]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri passes a command's arguments by value"
)]
pub(crate) fn take_settings_request(request: State<'_, SettingsRequest>) -> bool {
    request.0.swap(false, Ordering::SeqCst)
}

/// Opens terminals for the local services of this app.
#[derive(Debug, Clone)]
pub(crate) struct Own(pub(crate) AppHandle);

impl OwnApp for Own {
    fn kubectl(&self, args: Vec<String>) -> Output<'_> {
        let env = environment(&self.0.state::<App>());
        let ran = tauri::async_runtime::spawn_blocking(move || run(&env, &args));
        Box::pin(async move { ran.await.map_err(|e| AppError::Failed(e.to_string()))? })
    }

    fn open(&self, args: Vec<String>, beside: Option<Vec<String>>) -> Output<'_, Option<String>> {
        let app = self.0.state::<App>();
        let (env, chosen) = (environment(&app), chosen(&app));
        let started = tauri::async_runtime::spawn_blocking(move || {
            start(&env, chosen.as_deref(), &args, beside.as_deref())
        });
        Box::pin(async move { started.await.map_err(|e| AppError::Failed(e.to_string()))? })
    }
}

/// `program` in a folder of the `PATH` of `env`. An entry that is not an absolute path names a
/// folder of wherever the app runs, so it is left out.
fn find(env: &ChildEnv, program: &str) -> Option<PathBuf> {
    let path = env.get(OsStr::new("PATH"))?;
    let folders = std::env::split_paths(path).filter(|folder| folder.is_absolute());
    let path = std::env::join_paths(folders).ok()?;
    which::which_in(program, Some(path), std::env::temp_dir()).ok()
}

/// `kubectl`. On Windows only the program itself: `cmd.exe`, which runs a batch file, does not
/// take every argument as it is.
fn kubectl(env: &ChildEnv) -> Result<PathBuf, AppError> {
    let name = if cfg!(windows) {
        "kubectl.exe"
    } else {
        "kubectl"
    };
    find(env, name).ok_or(AppError::NoKubectl)
}

fn failed(error: impl std::fmt::Display) -> AppError {
    AppError::Failed(error.to_string())
}

/// Runs `kubectl` without a window and returns its standard output.
fn run(env: &ChildEnv, args: &[String]) -> Result<String, AppError> {
    let mut command = Command::new(kubectl(env)?);
    command.args(args).envs(env.vars()).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // No console window for a command nobody reads.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output().map_err(failed)?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(AppError::Failed(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ))
    }
}

#[cfg(target_os = "macos")]
fn installed(app: &Known, _env: &ChildEnv) -> bool {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::NSString;
    NSWorkspace::sharedWorkspace()
        .URLForApplicationWithBundleIdentifier(&NSString::from_str(app.id))
        .is_some()
}

#[cfg(target_os = "linux")]
fn installed(app: &Known, env: &ChildEnv) -> bool {
    find(env, app.id).is_some()
}

#[cfg(windows)]
fn installed(_app: &Known, _env: &ChildEnv) -> bool {
    false
}

/// Opens a terminal that runs `kubectl` with `args`: in the app `chosen`, or in the system's
/// default when it is gone, which is then named.
#[cfg(unix)]
fn start(
    env: &ChildEnv,
    chosen: Option<&str>,
    args: &[String],
    beside: Option<&[String]>,
) -> Result<Option<String>, AppError> {
    let kubectl = kubectl(env)?;
    let script = script::write(&script::text(env, &kubectl, args, beside)).map_err(failed)?;
    let opened = open(env, chosen, &script);
    if opened.is_err() {
        // It was not run, so it did not delete itself.
        let _removed = std::fs::remove_file(&script);
    }
    opened
}

#[cfg(target_os = "macos")]
fn open(
    _env: &ChildEnv,
    chosen: Option<&str>,
    script: &std::path::Path,
) -> Result<Option<String>, AppError> {
    let with = |app: &[&str]| {
        Command::new("/usr/bin/open")
            .args(app)
            .arg(script)
            .stdin(Stdio::null())
            .output()
            .map_err(failed)
    };
    if let Some(id) = chosen
        && with(&["-b", id])?.status.success()
    {
        return Ok(None);
    }
    let output = with(&[])?;
    if output.status.success() {
        Ok(chosen.map(name))
    } else {
        Err(failed(String::from_utf8_lossy(&output.stderr).trim()))
    }
}

#[cfg(target_os = "linux")]
fn open(
    env: &ChildEnv,
    chosen: Option<&str>,
    script: &std::path::Path,
) -> Result<Option<String>, AppError> {
    let chosen = chosen.map(|id| (id, KNOWN.iter().find(|app| app.id == id)));
    let own = chosen.and_then(|(_, app)| app);
    let defaults = [
        known("xdg-terminal-exec", "", &[]),
        known("x-terminal-emulator", "", &["-e"]),
    ];
    let (app, program) = own
        .into_iter()
        .chain(&defaults)
        .chain(KNOWN)
        .find_map(|app| Some((app, find(env, app.id)?)))
        .ok_or(AppError::NoTerminal)?;
    let child = Command::new(program)
        .args(app.before)
        .args(["/bin/sh".as_ref(), script.as_os_str()])
        .envs(env.vars())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(failed)?;
    opened(child, app.id, script, PATIENCE)?;
    Ok(chosen.filter(|_| own != Some(app)).map(|(id, _)| name(id)))
}

/// How long a terminal app may take before its script runs.
#[cfg(target_os = "linux")]
const PATIENCE: Duration = Duration::from_secs(5);

/// Waits until the terminal `child` runs `script`, whose first step is to delete itself. Fails when
/// `child` fails before that, such as without a display. After `patience` the terminal counts as
/// opened: a slow one is no failure.
#[cfg(any(target_os = "linux", all(unix, test)))]
fn opened(
    mut child: Child,
    program: &str,
    script: &std::path::Path,
    patience: Duration,
) -> Result<(), AppError> {
    let began = Instant::now();
    while script.exists() && began.elapsed() < patience {
        // Some apps end at once with success and leave the window to a service of theirs.
        if let Some(status) = child.try_wait().map_err(failed)?
            && !status.success()
            && script.exists()
        {
            return Err(failed(format!("{program} ended with {status}")));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // Other apps stay until their window closes.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Windows gives a console program that a window starts a new window of the default terminal. What
/// belongs `beside` it runs after it, with no input. A quit of the app does not end the terminal.
#[cfg(windows)]
fn start(
    env: &ChildEnv,
    _chosen: Option<&str>,
    args: &[String],
    beside: Option<&[String]>,
) -> Result<Option<String>, AppError> {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    let mut child = Command::new(kubectl(env)?)
        .args(args)
        .envs(env.vars())
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map_err(failed)?;
    let env = env.clone();
    let beside = beside.map(<[String]>::to_vec);
    std::thread::spawn(move || {
        let _ended = child.wait();
        beside.map(|args| run(&env, &args))
    });
    Ok(None)
}

#[cfg(unix)]
mod script {
    use std::ffi::OsStr;
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use zeabur_local::own_terminal::quoted;

    use crate::env::ChildEnv;

    /// A script that runs `kubectl` with `args`. When `kubectl` fails within seconds, such as with
    /// a refusal, the window stays until the person has read why.
    ///
    /// `beside` runs with a pipe as its input. Only the first `kubectl` holds the other end, so the
    /// input ends with it, or with the whole script when its window is closed.
    pub(super) fn text(
        env: &ChildEnv,
        kubectl: &Path,
        args: &[String],
        beside: Option<&[String]>,
    ) -> String {
        // The `PATH` of the login shell, for a credential plugin that `kubectl` starts.
        let path = env
            .get(OsStr::new("PATH"))
            .and_then(OsStr::to_str)
            .map_or_else(String::new, |path| {
                format!("export PATH={}\n", quoted(path))
            });
        let command = |args: &[String]| {
            std::iter::once(quoted(&kubectl.display().to_string()))
                .chain(args.iter().map(|arg| quoted(arg)))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let run = beside.map_or_else(
            || format!("{}\ncode=$?", command(args)),
            |beside| {
                format!(
                    "exec 3>&1\n\
                     code=$(exec 4>&1; {{ {} >&3; echo $? >&4; }} | {} >/dev/null 2>&1)",
                    command(args),
                    command(beside),
                )
            },
        );
        format!(
            "#!/bin/sh\n\
             rm -f -- \"$0\"\n\
             {path}\
             began=$(date +%s)\n\
             {run}\n\
             if [ \"${{code:-1}}\" -ne 0 ] && [ $(($(date +%s) - began)) -lt 5 ]; then\n\
             \tprintf '\\nPress Enter to close.'\n\
             \tread -r _\n\
             fi\n\
             exit \"${{code:-1}}\"\n"
        )
    }

    /// Writes `text` to a new file that only the person can read or run.
    pub(super) fn write(text: &str) -> std::io::Result<PathBuf> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "zeabur-terminal-{now:x}-{}.command",
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            // Fails on a file or link that someone else put there.
            .create_new(true)
            .mode(0o700)
            .open(&path)?;
        if let Err(error) = file.write_all(text.as_bytes()) {
            let _removed = std::fs::remove_file(&path);
            return Err(error);
        }
        Ok(path)
    }
}

#[cfg(unix)]
#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    fn env(path: &str) -> ChildEnv {
        let mut env = ChildEnv::default();
        env.set(OsString::from("PATH"), OsString::from(path));
        env
    }

    fn quoted(path: &std::path::Path) -> String {
        zeabur_local::own_terminal::quoted(&path.display().to_string())
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("zeabur {name}'s {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_program_is_only_found_in_an_absolute_folder() {
        let folder = folder("path");
        let program = folder.join("zeabur-test-program");
        std::fs::write(&program, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let inside = folder.file_name().unwrap().to_str().unwrap();
        assert_eq!(find(&env(inside), "zeabur-test-program"), None);
        let path = format!("{inside}:{}", folder.display());
        assert_eq!(find(&env(&path), "zeabur-test-program"), Some(program));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// The script is run by a real shell, with a `kubectl` that writes down each argument.
    #[test]
    fn kubectl_gets_each_argument_as_it_is_and_the_script_is_gone() {
        let folder = folder("args");
        let said = folder.join("said");
        let kubectl = folder.join("kubectl");
        std::fs::write(
            &kubectl,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$PATH\" \"$@\" > {}\n",
                quoted(&said)
            ),
        )
        .unwrap();
        std::fs::set_permissions(&kubectl, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:/usr/bin:/bin", folder.display());
        let args = [
            "--kubeconfig=/Users/a b/it's/config",
            "--context=$(id) `id` ; \"x\" \\",
            "exec",
            "",
        ]
        .map(str::to_owned);
        let text = script::text(&env(&path), &kubectl, &args, None);
        let script = script::write(&text).unwrap();
        let mode = std::fs::metadata(&script).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        assert!(Command::new(&script).status().unwrap().success());
        let said = std::fs::read_to_string(said).unwrap();
        let lines: Vec<&str> = said.split('\n').collect();
        assert_eq!(lines[0], path);
        assert_eq!(lines[1..=args.len()], args);
        assert!(!script.exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// `kubectl` ends with the code 3 after `exec`, or is killed; both end the input of `leave`.
    #[test]
    fn what_runs_beside_a_terminal_sees_its_end() {
        let folder = folder("beside");
        let left = folder.join("left");
        let kubectl = folder.join("kubectl");
        std::fs::write(
            &kubectl,
            format!(
                "#!/bin/sh\n\
                 case $1 in\n\
                 leave) cat; echo left > {} ;;\n\
                 exec) echo shown; sleep 5.5; exit 3 ;;\n\
                 killed) kill -9 $$ ;;\n\
                 esac\n",
                quoted(&left)
            ),
        )
        .unwrap();
        std::fs::set_permissions(&kubectl, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:/usr/bin:/bin", folder.display());
        let beside = ["leave".to_owned()];
        for (terminal, shown, code) in [("exec", "shown\n", Some(3)), ("killed", "", None)] {
            let args = [terminal.to_owned()];
            let text = script::text(&env(&path), &kubectl, &args, Some(&beside));
            let script = script::write(&text).unwrap();
            let output = Command::new(&script).stdin(Stdio::null()).output().unwrap();
            let said = String::from_utf8_lossy(&output.stdout).into_owned();
            assert!(said.starts_with(shown), "{said}");
            if code.is_some() {
                assert_eq!(output.status.code(), code);
            }
            assert_eq!(std::fs::read_to_string(&left).unwrap(), "left\n");
            std::fs::remove_file(&left).unwrap();
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_terminal_that_fails_before_its_script_runs_has_not_opened() {
        let folder = folder("opened");
        let script = folder.join("script");
        let ran = |terminal: &str, patience| {
            std::fs::write(&script, "").unwrap();
            let child = Command::new("/bin/sh")
                .args(["-c", terminal, "sh"])
                .arg(&script)
                .spawn()
                .unwrap();
            opened(child, "xterm", &script, patience)
        };
        let long = Duration::from_secs(30);
        assert_eq!(
            ran("exit 1", long),
            Err(failed("xterm ended with exit status: 1"))
        );
        // Its script ran, whatever it ends with; also when a service opens the window later.
        assert_eq!(ran("rm \"$1\"; exit 1", long), Ok(()));
        assert_eq!(ran("(sleep 0.2; rm \"$1\") & exit 0", long), Ok(()));
        // Slow, and not known to have failed.
        assert_eq!(ran("sleep 1", Duration::from_millis(50)), Ok(()));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn without_kubectl_nothing_opens() {
        let started = start(&env("/nonexistent"), None, &["version".to_owned()], None);
        assert_eq!(started, Err(AppError::NoKubectl));
    }

    #[test]
    fn the_settings_list_what_is_installed_and_a_chosen_app_that_is_gone() {
        let first = KNOWN[0];
        let gone = KNOWN[1];
        let shown = view(Some(gone.id.to_owned()), |app| *app == first);
        let apps: Vec<_> = shown
            .apps
            .iter()
            .map(|app| (app.name.as_str(), app.missing))
            .collect();
        assert_eq!(apps, [(first.name, false), (gone.name, true)]);
    }
}
