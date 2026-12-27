//! Cluster windows. Each one starts the local service (`zeabur-local`) for its kubeconfig file and
//! context, loads the service's one-time link, and stops the service when the window closes.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use zeabur_local::telemetry::{Connection, Local};
use zeabur_local::{ConnectError, Kubeconfig, Running, ServiceError, Settings};

use crate::env::ChildEnv;
use crate::output;

/// The kubeconfig file and context a cluster window opens.
#[derive(Clone, Debug)]
pub(crate) struct Target {
    pub(crate) file: PathBuf,
    pub(crate) context: String,
}

/// What each cluster window opens and the service it runs, by window label.
#[derive(Debug, Default)]
pub(crate) struct Clusters {
    targets: Mutex<HashMap<String, (u64, Target)>>,
    next: AtomicU64,
    running: Mutex<HashMap<String, Running>>,
    /// The experience program: how each start connected.
    telemetry: Local,
}

impl Clusters {
    pub(crate) fn new(telemetry: Local) -> Self {
        Self {
            telemetry,
            ..Self::default()
        }
    }

    /// Waits a moment for the queued usage events to be sent. Call it before the app exits.
    pub(crate) async fn close(&self) {
        self.telemetry.close().await;
    }

    pub(crate) fn set_target(&self, label: &str, target: Target) {
        self.targets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                label.to_owned(),
                (self.next.fetch_add(1, Ordering::Relaxed), target),
            );
    }

    /// Starts the service for the window `label`, replacing one it already runs, and returns the
    /// link to load. Each call takes a new id, so an earlier call that finishes later is dropped.
    /// `terminal` opens the window's terminals.
    pub(crate) async fn start(
        &self,
        label: &str,
        env: &ChildEnv,
        terminal: Arc<dyn zeabur_local::App>,
    ) -> Result<String, String> {
        let (id, target) = self
            .begin(label)
            .ok_or_else(|| "This window has no cluster to open.".to_owned())?;
        self.stop(label);
        let own: Vec<(OsString, OsString)> = std::env::vars_os().collect();
        let kubeconfig = read(&target, &env.changed_from(&own)).inspect_err(|_| {
            self.telemetry.connected(Connection::Other);
        })?;
        let started = zeabur_local::start_from(
            kubeconfig,
            target.file,
            &target.context,
            Settings::default(),
            terminal,
            &self.telemetry,
        )
        .await;
        self.telemetry.connected(
            started
                .as_ref()
                .map_or_else(ServiceError::connection, |_| Connection::Connected),
        );
        let running = started.map_err(|error| {
            if matches!(error, ServiceError::Kubeconfig(ConnectError::Proxy)) {
                "proxy-url".to_owned()
            } else {
                error.to_string()
            }
        })?;
        let url = running.url().to_owned();
        let targets = self.targets.lock().unwrap_or_else(PoisonError::into_inner);
        if lookup(&targets, label).is_none_or(|(now, _)| now != id) {
            drop(targets);
            stop_later(running);
            return Err("This window was closed.".to_owned());
        }
        self.running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(label.to_owned(), running);
        drop(targets);
        Ok(url)
    }

    fn begin(&self, label: &str) -> Option<(u64, Target)> {
        let mut targets = self.targets.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = targets.get_mut(label)?;
        entry.0 = self.next.fetch_add(1, Ordering::Relaxed);
        let started = entry.clone();
        drop(targets);
        Some(started)
    }

    /// The address of the service the window `label` runs.
    pub(crate) fn service(&self, label: &str) -> Option<tauri::Url> {
        let running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        running.get(label)?.url().parse().ok()
    }

    /// Forgets the window `label` and stops its service.
    pub(crate) fn closed(&self, label: &str) {
        self.targets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(label);
        self.stop(label);
    }

    fn stop(&self, label: &str) {
        let running = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(label);
        if let Some(running) = running {
            stop_later(running);
        }
    }
}

fn stop_later(running: Running) {
    tauri::async_runtime::spawn(async move {
        if let Err(err) = running.stop().await {
            output::warn(&format!("the local service stopped with an error: {err}"));
        }
    });
}

fn lookup(targets: &HashMap<String, (u64, Target)>, label: &str) -> Option<(u64, Target)> {
    targets.get(label).cloned()
}

/// Reads the target's file and gives every exec credential plugin in it the variables of the
/// login shell (`vars`), unless the entry sets them itself.
fn read(target: &Target, vars: &[(String, String)]) -> Result<Kubeconfig, String> {
    let mut kubeconfig = Kubeconfig::read_from(&target.file)
        .map_err(|e| format!("cannot read {}: {e}", target.file.display()))?;
    for named in &mut kubeconfig.auth_infos {
        if let Some(exec) = named.auth_info.as_mut().and_then(|a| a.exec.as_mut()) {
            let list = exec.env.get_or_insert_with(Vec::new);
            for (name, value) in vars {
                let set = list
                    .iter()
                    .any(|entry| entry.get("name").is_some_and(|n| n == name));
                if !set {
                    list.push(HashMap::from([
                        ("name".to_owned(), name.clone()),
                        ("value".to_owned(), value.clone()),
                    ]));
                }
            }
        }
    }
    Ok(kubeconfig)
}

#[cfg(test)]
mod tests {
    use zeabur_local::own_terminal::{AppError, Output};
    use zeabur_local::telemetry::{Client, Show, Switch};

    use super::*;

    struct NoTerminal;

    impl zeabur_local::App for NoTerminal {
        fn kubectl(&self, _args: Vec<String>) -> Output<'_> {
            Box::pin(std::future::ready(Err(AppError::NoKubectl)))
        }

        fn open(
            &self,
            _args: Vec<String>,
            _beside: Option<Vec<String>>,
        ) -> Output<'_, Option<String>> {
            Box::pin(std::future::ready(Err(AppError::NoKubectl)))
        }
    }

    #[test]
    fn a_startup_belongs_to_the_window_that_began_it() {
        let target = Target {
            file: PathBuf::from("config"),
            context: "c".to_owned(),
        };
        let clusters = Clusters::default();
        let id = |c: &Clusters| lookup(&c.targets.lock().unwrap(), "cluster-a").map(|(id, _)| id);
        clusters.set_target("cluster-a", target.clone());
        let first = id(&clusters);
        clusters.closed("cluster-a");
        assert_eq!(id(&clusters), None);
        clusters.set_target("cluster-a", target);
        assert!(id(&clusters).is_some());
        assert_ne!(id(&clusters), first);
    }

    #[test]
    fn a_proxy_context_returns_the_localized_error_key() {
        let file =
            std::env::temp_dir().join(format!("zeabur-kubeconfig-context-{}", std::process::id()));
        std::fs::write(
            &file,
            "apiVersion: v1
kind: Config
contexts:
- name: shop
  context: {cluster: dev}
clusters:
- name: dev
  cluster: {server: 'https://dev.example', proxy-url: 'http://proxy.example:3128'}
",
        )
        .unwrap();
        let clusters = Clusters::default();
        clusters.set_target(
            "cluster-a",
            Target {
                file: file.clone(),
                context: "shop".to_owned(),
            },
        );
        let result = tauri::async_runtime::block_on(clusters.start(
            "cluster-a",
            &ChildEnv::default(),
            Arc::new(NoTerminal),
        ));
        std::fs::remove_file(file).unwrap();
        assert_eq!(result.unwrap_err(), "proxy-url");
    }

    #[test]
    fn a_start_reports_how_it_connected() {
        let shown = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&shown);
        let show: Show = Arc::new(move |body| log.lock().unwrap().push(body.to_owned()));
        let telemetry = Local::with(
            Switch::Debug,
            &PathBuf::from("/nonexistent"),
            Client::Desktop,
            show,
        );
        let clusters = Clusters::new(telemetry);
        clusters.set_target(
            "cluster-a",
            Target {
                file: PathBuf::from("/nonexistent"),
                context: "c".to_owned(),
            },
        );
        drop(tauri::async_runtime::block_on(clusters.start(
            "cluster-a",
            &ChildEnv::default(),
            Arc::new(NoTerminal),
        )));
        let body = shown.lock().unwrap().remove(0);
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["batch"][0]["event"], "cluster_connected");
        assert_eq!(body["batch"][0]["properties"]["client"], "desktop");
        assert_eq!(body["batch"][0]["properties"]["result"], "other");
    }

    #[test]
    fn a_second_start_drops_the_first() {
        let clusters = Clusters::default();
        clusters.set_target(
            "cluster-a",
            Target {
                file: PathBuf::from("/nonexistent"),
                context: "c".to_owned(),
            },
        );
        let before = lookup(&clusters.targets.lock().unwrap(), "cluster-a").map(|(id, _)| id);
        drop(tauri::async_runtime::block_on(clusters.start(
            "cluster-a",
            &ChildEnv::default(),
            Arc::new(NoTerminal),
        )));
        let after = lookup(&clusters.targets.lock().unwrap(), "cluster-a").map(|(id, _)| id);
        assert_ne!(before, after);
    }

    #[test]
    fn exec_plugins_get_the_shell_variables_they_do_not_set() {
        let dir = std::env::temp_dir().join(format!("zeabur-desktop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config");
        std::fs::write(
            &file,
            "apiVersion: v1\nkind: Config\nusers:\n- name: eks\n  user:\n    exec:\n      \
             apiVersion: client.authentication.k8s.io/v1\n      command: aws\n      env:\n      \
             - name: AWS_PROFILE\n        value: prod\n- name: plain\n  user:\n    token: t\n",
        )
        .unwrap();
        let target = Target {
            file,
            context: "eks".to_owned(),
        };
        let vars = vec![
            ("PATH".to_owned(), "/opt/homebrew/bin:/usr/bin".to_owned()),
            ("AWS_PROFILE".to_owned(), "dev".to_owned()),
        ];
        let kubeconfig = read(&target, &vars).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();

        let mut env = Vec::new();
        for named in &kubeconfig.auth_infos {
            let exec = named.auth_info.as_ref().and_then(|a| a.exec.as_ref());
            for entry in exec.and_then(|e| e.env.as_ref()).into_iter().flatten() {
                env.push((
                    named.name.clone(),
                    entry["name"].clone(),
                    entry["value"].clone(),
                ));
            }
        }
        assert_eq!(
            env,
            vec![
                (
                    "eks".to_owned(),
                    "AWS_PROFILE".to_owned(),
                    "prod".to_owned()
                ),
                (
                    "eks".to_owned(),
                    "PATH".to_owned(),
                    "/opt/homebrew/bin:/usr/bin".to_owned()
                ),
            ]
        );
    }
}
