//! Zeabur Desktop. It lists every context of every kubeconfig source and opens Zeabur for the ones
//! the person picks, each in its own window with its own local service (`cluster.rs`).

// A Windows release build is a GUI program, with no console window beside it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

mod chrome;
mod cluster;
mod env;
#[cfg(any(target_os = "linux", windows, test))]
mod keys;
mod links;
mod menu;
mod output;
mod sources;
mod terminal;
mod update;
#[cfg(windows)]
mod win32;

use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Mutex, PoisonError, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use env::{ChildEnv, ShellRead};
use serde::{Deserialize, Serialize};
use sources::{ContextKey, ContextView, SourceKind, SourceRef, SourceView};
use tauri::{Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

/// What the app remembers between launches, in `settings.json`. Kubeconfig files are read in
/// place and never written.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Saved {
    /// Files the person added.
    added: Vec<PathBuf>,
    /// Default paths the person removed from the list.
    hidden_defaults: Vec<PathBuf>,
    /// The terminal app that terminals open in ([`terminal`]); `None` for the system's default.
    terminal: Option<String>,
}

impl Saved {
    /// What `settings.json` in `config_dir` holds; the defaults when there is no file. The error is
    /// `InvalidData` when the file reads but does not hold settings.
    fn read(config_dir: &Path) -> io::Result<Self> {
        match std::fs::read(config_dir.join("settings.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err),
        }
    }

    /// Changes what `settings.json` holds and returns the result. A file that does not hold
    /// settings is renamed first, so the person can still get back what is in it.
    fn change(config_dir: &Path, change: impl FnOnce(&mut Self)) -> io::Result<Self> {
        let path = config_dir.join("settings.json");
        let mut saved = match Self::read(config_dir) {
            Err(err) if err.kind() == io::ErrorKind::InvalidData => {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default();
                let aside = format!("settings-unreadable-{}.json", now.as_millis());
                std::fs::rename(&path, config_dir.join(aside))?;
                Self::default()
            }
            read => read?,
        };
        change(&mut saved);
        std::fs::create_dir_all(config_dir)?;
        // A new file that then takes the name: a write that stops halfway leaves the old one.
        let new = config_dir.join("settings.json.new");
        let mut file = std::fs::File::create(&new)?;
        file.write_all(&serde_json::to_vec_pretty(&saved)?)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&new, &path)?;
        Ok(saved)
    }
}

struct App {
    config_dir: PathBuf,
    saved: Mutex<Saved>,
    /// The app's own environment until the login shell's has been read, then the merged one.
    env: RwLock<ChildEnv>,
    shell: Mutex<ShellRead>,
    clusters: cluster::Clusters,
}

impl App {
    /// Changes the saved settings and writes them to `settings.json`.
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the lock is held until the file is written, so two changes cannot write out of order"
    )]
    fn update(&self, change: impl FnOnce(&mut Saved)) -> Result<(), String> {
        let mut saved = self.saved.lock().unwrap_or_else(PoisonError::into_inner);
        *saved = Saved::change(&self.config_dir, change).map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    sources: Vec<SourceView>,
    contexts: Vec<ContextView>,
    shell: ShellRead,
}

fn source_list(saved: &Saved, env: &ChildEnv) -> Vec<(String, SourceKind, PathBuf)> {
    let mut list = Vec::new();
    let kubeconfig = env.get(OsStr::new("KUBECONFIG")).map(OsString::from);
    let defaults = sources::default_paths(kubeconfig, std::env::home_dir());
    list.extend(
        defaults
            .into_iter()
            .filter(|path| !saved.hidden_defaults.contains(path) && path.exists())
            .map(|path| {
                (
                    format!("default:{}", path.display()),
                    SourceKind::Default,
                    path,
                )
            }),
    );
    list.extend(saved.added.iter().map(|path| {
        (
            format!("added:{}", path.display()),
            SourceKind::File,
            path.clone(),
        )
    }));
    list
}

#[tauri::command]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri passes a command's arguments by value"
)]
fn snapshot(app: State<'_, App>) -> Snapshot {
    read_snapshot(&app)
}

fn read_snapshot(app: &App) -> Snapshot {
    let env = app
        .env
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let list = source_list(
        &app.saved.lock().unwrap_or_else(PoisonError::into_inner),
        &env,
    );
    let refs: Vec<_> = list
        .iter()
        .map(|(id, kind, path)| SourceRef {
            id: id.clone(),
            kind: *kind,
            path,
        })
        .collect();
    let (sources, contexts) = sources::read_all(&refs, &env);
    Snapshot {
        sources,
        contexts,
        shell: app
            .shell
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone(),
    }
}

/// Adds kubeconfig files from the file picker.
#[tauri::command]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri passes a command's arguments by value"
)]
fn add_paths(app: State<'_, App>, paths: Vec<PathBuf>) -> Result<(), String> {
    app.update(|saved| {
        for path in paths {
            saved.hidden_defaults.retain(|p| p != &path);
            if !saved.added.contains(&path) {
                saved.added.push(path);
            }
        }
    })
}

#[tauri::command]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri passes a command's arguments by value"
)]
fn remove_source(app: State<'_, App>, id: String) -> Result<(), String> {
    app.update(|saved| {
        if let Some(path) = id.strip_prefix("default:") {
            saved.hidden_defaults.push(PathBuf::from(path));
        } else if let Some(path) = id.strip_prefix("added:") {
            let path = PathBuf::from(path);
            saved.added.retain(|added| added != &path);
        }
    })
}

/// Opens a window for one context. The window starts the context's local service from
/// `cluster.html` (`start_cluster`). Async: building a window in a synchronous command deadlocks
/// on Windows.
#[tauri::command]
async fn open_cluster(
    handle: tauri::AppHandle,
    app: State<'_, App>,
    key: ContextKey,
    lang: String,
) -> Result<(), String> {
    let label = key.window_label();
    if let Some(window) = handle.get_webview_window(&label) {
        return window.set_focus().map_err(|e| e.to_string());
    }
    if !read_snapshot(&app).contexts.iter().any(|c| c.key == key) {
        return Err(format!("{} is no longer in the kubeconfig", key.name));
    }
    let ContextKey { file, name } = key;
    let mut page = "tauri://localhost/cluster.html"
        .parse::<tauri::Url>()
        .map_err(|e| e.to_string())?;
    page.query_pairs_mut().append_pair("name", &name);
    let url = WebviewUrl::App(format!("cluster.html?{}", page.query().unwrap_or_default()).into());
    app.clusters.set_target(
        &label,
        cluster::Target {
            file: PathBuf::from(file),
            context: name.clone(),
        },
    );
    // Without a matching locale the web interface follows the system languages.
    let locale = if ["en", "zh-TW", "zh-CN"].contains(&lang.as_str()) {
        format!("localStorage.setItem('zeabur.locale', '\"{lang}\"')")
    } else {
        "localStorage.removeItem('zeabur.locale')".to_owned()
    };
    let script = format!("try {{ {locale} }} catch {{}}");
    let builder = WebviewWindowBuilder::new(&handle, &label, url)
        .title(format!("{name} - Zeabur"))
        .initialization_script(&script);
    let builder = links::open_new_windows(&handle, &label, builder);
    let builder = chrome::cluster_window(&handle, builder);
    let window = builder.build().map_err(|e| e.to_string())?;
    chrome::window_built(&window);
    Ok(())
}

/// Starts the local service of the calling cluster window and loads its link in that window.
#[tauri::command]
async fn start_cluster(window: tauri::WebviewWindow, app: State<'_, App>) -> Result<(), String> {
    let env = app
        .env
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let terminal = std::sync::Arc::new(terminal::Own(window.app_handle().clone()));
    let link = app.clusters.start(window.label(), &env, terminal).await?;
    let url = link.parse::<tauri::Url>().map_err(|e| e.to_string())?;
    window.navigate(url).map_err(|e| e.to_string())
}

/// Closes the calling cluster window and shows the chooser. Async, because it can build the
/// chooser window.
#[tauri::command]
async fn back_to_chooser(window: tauri::WebviewWindow) -> Result<(), String> {
    chrome::show_chooser(window.app_handle()).map_err(|e| e.to_string())?;
    window.close().map_err(|e| e.to_string())
}

/// The app's config, icons and assets, which `build.rs` generates with `tauri-build`.
#[expect(
    clippy::default_trait_access,
    clippy::exit,
    clippy::expect_used,
    clippy::manual_string_new,
    clippy::option_if_let_else,
    clippy::print_stderr,
    clippy::single_match_else,
    clippy::str_to_string,
    clippy::unwrap_used,
    reason = "tauri-build generates this code"
)]
#[cfg_attr(
    not(windows),
    expect(
        clippy::unseparated_literal_suffix,
        reason = "tauri-build generates this code"
    )
)]
fn context() -> tauri::Context {
    tauri::tauri_build_context!()
}

fn setup(tauri_app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let config_dir = tauri_app.path().app_config_dir()?;
    let saved = Saved::read(&config_dir).unwrap_or_else(|err| {
        output::warn(&format!("cannot read settings.json: {err}"));
        Saved::default()
    });
    tauri_app.manage(App {
        config_dir,
        saved: Mutex::new(saved),
        env: RwLock::new(ChildEnv::from_process()),
        shell: Mutex::new(ShellRead::Pending),
        clusters: cluster::Clusters::new(telemetry()),
    });

    // A login shell can take seconds; the window opens without waiting and reloads on the
    // event.
    let handle = tauri_app.handle().clone();
    std::thread::spawn(move || {
        let (merged, read) = env::load(ChildEnv::from_process());
        let app = handle.state::<App>();
        *app.env.write().unwrap_or_else(PoisonError::into_inner) = merged;
        *app.shell.lock().unwrap_or_else(PoisonError::into_inner) = read;
        if let Err(err) = handle.emit("shell-env", ()) {
            output::warn(&format!("cannot reload the window: {err}"));
        }
    });

    #[cfg(target_os = "macos")]
    chrome::allow_title_bar(tauri_app.handle())?;
    chrome::show_chooser(tauri_app.handle())?;
    update::check_on_start(tauri_app.handle());
    Ok(())
}

/// The experience program as `config.yaml` and the environment set it, the same as for
/// `zeaburctl ui`.
fn telemetry() -> zeabur_local::telemetry::Local {
    let show: zeabur_local::telemetry::Show =
        std::sync::Arc::new(|body| output::warn(&format!("telemetry: {body}")));
    zeabur_local::telemetry::Local::from_env(zeabur_local::telemetry::Client::Desktop, show)
        .unwrap_or_else(|error| {
            output::warn(&format!("{error}; no usage data is sent until it is fixed"));
            zeabur_local::telemetry::Local::default()
        })
}

fn main() -> ExitCode {
    let context = context();
    #[cfg(windows)]
    chrome::set_app_id(&context.config().identifier);
    let builder = tauri::Builder::default();
    // It comes first, as the plugin requires.
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        if let Err(err) = chrome::show_chooser(app) {
            output::warn(&format!("cannot open the chooser: {err}"));
        }
    }));
    let builder = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(update::Updates::default())
        .manage(terminal::SettingsRequest::default());
    #[cfg(target_os = "macos")]
    let builder = builder.on_menu_event(menu::on_menu_event);
    let app = builder
        .setup(setup)
        .invoke_handler(tauri::generate_handler![
            snapshot,
            add_paths,
            remove_source,
            open_cluster,
            start_cluster,
            back_to_chooser,
            menu::set_menu,
            terminal::terminals,
            terminal::choose_terminal,
            terminal::take_settings_request,
            update::found_update,
            update::take_check_request,
            update::check_update,
            update::install_update,
            update::open_releases
        ])
        .build(context);
    match app {
        #[cfg(target_os = "linux")]
        Ok(_) if chrome::show_running_app() => ExitCode::SUCCESS,
        Ok(app) => {
            app.run(|handle, event| {
                if let tauri::RunEvent::WindowEvent {
                    label,
                    event: tauri::WindowEvent::Destroyed,
                    ..
                } = &event
                {
                    handle.state::<App>().clusters.closed(label);
                }
                if let (tauri::RunEvent::Exit, Some(app)) = (&event, handle.try_state::<App>()) {
                    tauri::async_runtime::block_on(app.clusters.close());
                }
                chrome::on_run_event(handle, event);
            });
            ExitCode::SUCCESS
        }
        Err(err) => {
            output::warn(&err.to_string());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An app whose settings are in a new directory for `test`.
    fn app(test: &str) -> App {
        let name = format!("zeabur-desktop-{test}-{}", std::process::id());
        let config_dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&config_dir).unwrap();
        App {
            config_dir,
            saved: Mutex::default(),
            env: RwLock::default(),
            shell: Mutex::new(ShellRead::Pending),
            clusters: cluster::Clusters::default(),
        }
    }

    #[test]
    fn the_chosen_terminal_app_is_there_after_a_restart() {
        let app = app("saved");
        app.update(|saved| saved.terminal = Some("kitty".to_owned()))
            .unwrap();
        let read = Saved::read(&app.config_dir).unwrap();
        std::fs::remove_dir_all(&app.config_dir).unwrap();
        assert_eq!(read.terminal.as_deref(), Some("kitty"));
    }

    #[test]
    fn a_change_keeps_a_settings_file_that_does_not_read() {
        let app = app("unreadable");
        let broken = r#"{"added": ["/srv/kube/team.yaml"],"#;
        std::fs::write(app.config_dir.join("settings.json"), broken).unwrap();
        app.update(|saved| saved.terminal = Some("kitty".to_owned()))
            .unwrap();
        let read = Saved::read(&app.config_dir).unwrap();
        let kept = std::fs::read_dir(&app.config_dir)
            .unwrap()
            .any(|file| std::fs::read_to_string(file.unwrap().path()).unwrap() == broken);
        std::fs::remove_dir_all(&app.config_dir).unwrap();
        assert_eq!(read.terminal.as_deref(), Some("kitty"));
        assert!(kept);
    }

    /// The new settings are another file, so the old one stays whole until they are complete.
    #[cfg(unix)]
    #[test]
    fn a_change_does_not_write_into_the_settings_file() {
        let app = app("in-place");
        let path = app.config_dir.join("settings.json");
        std::fs::write(&path, r#"{"terminal": "kitty"}"#).unwrap();
        // A second name for the old file shows what happens to it.
        let old = app.config_dir.join("old");
        std::fs::hard_link(&path, &old).unwrap();
        app.update(|saved| saved.terminal = None).unwrap();
        let text = std::fs::read_to_string(&old).unwrap();
        std::fs::remove_dir_all(&app.config_dir).unwrap();
        assert_eq!(text, r#"{"terminal": "kitty"}"#);
    }
}
