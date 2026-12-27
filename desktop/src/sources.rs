//! Kubeconfig sources and the contexts in them. Each file is parsed on its own (no merging), so a
//! context name that appears in two files shows up twice, each with its file.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use kube::config::{AuthInfo, Kubeconfig};
use serde::{Deserialize, Serialize};

use crate::env::ChildEnv;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum SourceKind {
    /// `~/.kube/config`, or each path in `KUBECONFIG`.
    Default,
    /// A file the person added.
    File,
}

/// The default sources: each path in `KUBECONFIG`, or `~/.kube/config` when it is unset or empty.
/// The caller passes `KUBECONFIG` from the child environment.
pub(crate) fn default_paths(
    kubeconfig_env: Option<OsString>,
    home: Option<PathBuf>,
) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(value) = kubeconfig_env.filter(|v| !v.is_empty()) {
        paths.extend(std::env::split_paths(&value).filter(|path| !path.as_os_str().is_empty()));
        return paths;
    }
    if let Some(home) = home {
        paths.push(home.join(".kube").join("config"));
    }
    paths
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SourceView {
    pub(crate) id: String,
    pub(crate) kind: SourceKind,
    pub(crate) path: String,
    pub(crate) contexts: usize,
    /// Why the file could not be read or parsed.
    pub(crate) error: Option<String>,
    pub(crate) missing: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub(crate) enum Auth {
    /// Nothing the app can check is wrong.
    Ok { method: String },
    /// The exec plugin is not found at all.
    PluginMissing {
        command: String,
        hint: Option<String>,
    },
    /// The context names a user or cluster the file does not define.
    MissingEntry { what: String, name: String },
    /// A file the user entry points to does not exist.
    FileMissing { path: String },
}

/// Which context of which file. Both can hold any character, so they stay two values.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ContextKey {
    pub(crate) file: String,
    pub(crate) name: String,
}

impl ContextKey {
    /// The label of the context's window: the same context always gives the same label.
    pub(crate) fn window_label(&self) -> String {
        // No path holds a NUL, so it marks where the file ends.
        let bytes = self.file.bytes().chain([0]).chain(self.name.bytes());
        let hash = bytes.fold(0xCBF2_9CE4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
        });
        format!("cluster-{hash:016x}")
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ContextView {
    #[serde(flatten)]
    pub(crate) key: ContextKey,
    pub(crate) source_id: String,
    pub(crate) cluster: String,
    pub(crate) server: Option<String>,
    pub(crate) user: Option<String>,
    pub(crate) namespace: Option<String>,
    pub(crate) current: bool,
    pub(crate) auth: Auth,
}

pub(crate) struct SourceRef<'a> {
    pub(crate) id: String,
    pub(crate) kind: SourceKind,
    pub(crate) path: &'a Path,
}

/// Whether the exec plugin exists: an absolute path as it is, a name on the child environment's
/// `PATH`, which is the `PATH` the plugin runs with (and `PATHEXT` on Windows).
fn find_command(command: &str, env: &ChildEnv) -> bool {
    let path = env.get(std::ffi::OsStr::new("PATH"));
    which::which_in(command, path, std::env::current_dir().unwrap_or_default()).is_ok()
}

fn check_auth(info: &AuthInfo, env: &ChildEnv) -> Auth {
    if let Some(exec) = &info.exec {
        let command = exec.command.clone().unwrap_or_default();
        let mut env = env.clone();
        for entry in exec.env.iter().flatten() {
            if let (Some(name), Some(value)) = (entry.get("name"), entry.get("value")) {
                env.set(name.into(), value.into());
            }
        }
        if find_command(&command, &env) {
            return Auth::Ok {
                method: format!("exec {command}"),
            };
        }
        return Auth::PluginMissing {
            command,
            hint: exec.install_hint.clone(),
        };
    }
    // Inline data and a token win over a file naming the same credential, as in kube-rs.
    let files = [
        (
            &info.client_certificate,
            info.client_certificate_data.is_some(),
        ),
        (&info.client_key, info.client_key_data.is_some()),
        (&info.token_file, info.token.is_some()),
    ];
    for (file, inline) in files {
        if inline {
            continue;
        }
        if let Some(path) = file
            && !Path::new(path).is_file()
        {
            return Auth::FileMissing { path: path.clone() };
        }
    }
    let method = if info.token.is_some() || info.token_file.is_some() {
        "token"
    } else if info.client_certificate.is_some() || info.client_certificate_data.is_some() {
        "client certificate"
    } else if let Some(provider) = &info.auth_provider {
        return Auth::Ok {
            method: format!("auth-provider {}", provider.name),
        };
    } else {
        "none"
    };
    Auth::Ok {
        method: method.to_owned(),
    }
}

/// Reads every source and returns the sources with counts and the contexts of every file.
pub(crate) fn read_all(
    sources: &[SourceRef<'_>],
    env: &ChildEnv,
) -> (Vec<SourceView>, Vec<ContextView>) {
    let mut views = Vec::new();
    let mut contexts = Vec::new();
    for source in sources {
        let mut view = SourceView {
            id: source.id.clone(),
            kind: source.kind,
            path: source.path.display().to_string(),
            contexts: 0,
            error: None,
            missing: !source.path.exists(),
        };
        if !view.missing {
            match Kubeconfig::read_from(source.path) {
                Ok(config) => {
                    view.contexts = config.contexts.len();
                    contexts.extend(
                        config.contexts.iter().map(|named| {
                            context_view(&source.id, source.path, &config, named, env)
                        }),
                    );
                }
                Err(err) => view.error = Some(err.to_string()),
            }
        }
        views.push(view);
    }
    (views, contexts)
}

fn context_view(
    source_id: &str,
    file: &Path,
    config: &Kubeconfig,
    named: &kube::config::NamedContext,
    env: &ChildEnv,
) -> ContextView {
    let context = named.context.clone().unwrap_or_default();
    let cluster = config.clusters.iter().find(|c| c.name == context.cluster);
    let server = cluster
        .and_then(|c| c.cluster.as_ref())
        .and_then(|c| c.server.clone());
    let auth = match (cluster, &context.user) {
        (None, _) => Auth::MissingEntry {
            what: "cluster".into(),
            name: context.cluster.clone(),
        },
        (Some(_), None) => Auth::Ok {
            method: "none".into(),
        },
        (Some(_), Some(user)) => config
            .auth_infos
            .iter()
            .find(|a| &a.name == user)
            .map_or_else(
                || Auth::MissingEntry {
                    what: "user".into(),
                    name: user.clone(),
                },
                |entry| check_auth(&entry.auth_info.clone().unwrap_or_default(), env),
            ),
    };
    ContextView {
        key: ContextKey {
            file: file.display().to_string(),
            name: named.name.clone(),
        },
        source_id: source_id.to_owned(),
        cluster: context.cluster.clone(),
        server,
        user: context.user.clone(),
        namespace: context.namespace.clone(),
        current: config.current_context.as_deref() == Some(named.name.as_str()),
        auth,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use kube::config::ExecConfig;

    use super::*;

    #[test]
    fn kubeconfig_env_splits_on_the_platform_separator() {
        let home = Some(PathBuf::from("/home/a"));
        #[cfg(windows)]
        let value = OsString::from(r"C:\Users\a\.kube\config;D:\kube\team.yaml;");
        #[cfg(not(windows))]
        let value = OsString::from("/home/a/.kube/config:/srv/kube/team.yaml:");
        let paths = default_paths(Some(value), home.clone());
        #[cfg(windows)]
        let expected = [r"C:\Users\a\.kube\config", r"D:\kube\team.yaml"];
        #[cfg(not(windows))]
        let expected = ["/home/a/.kube/config", "/srv/kube/team.yaml"];
        assert_eq!(paths, expected.map(PathBuf::from));
        assert_eq!(
            default_paths(Some(OsString::new()), home),
            vec![PathBuf::from("/home/a/.kube/config")]
        );
        assert_eq!(default_paths(None, None), Vec::<PathBuf>::new());
    }

    #[test]
    fn kubeconfig_comes_from_the_app_then_the_login_shell_then_home() {
        let home = Some(PathBuf::from("/home/a"));
        let shell = [(
            OsString::from("KUBECONFIG"),
            OsString::from("/shell/config"),
        )];
        let from = |own: Vec<(OsString, OsString)>| {
            let env = ChildEnv::merge(own, &shell);
            default_paths(
                env.get(std::ffi::OsStr::new("KUBECONFIG"))
                    .map(OsString::from),
                home.clone(),
            )
        };
        let own = vec![(OsString::from("KUBECONFIG"), OsString::from("/app/config"))];
        assert_eq!(from(own), vec![PathBuf::from("/app/config")]);
        assert_eq!(from(Vec::new()), vec![PathBuf::from("/shell/config")]);
        let env = ChildEnv::merge(Vec::new(), &[]);
        let fallback = default_paths(
            env.get(std::ffi::OsStr::new("KUBECONFIG"))
                .map(OsString::from),
            home.clone(),
        );
        assert_eq!(fallback, vec![PathBuf::from("/home/a/.kube/config")]);
    }

    #[cfg(unix)]
    fn write_plugin(dir: &Path, name: &str) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(name), "").unwrap();
        std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[cfg(not(unix))]
    fn write_plugin(dir: &Path, name: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(name), "").unwrap();
    }

    #[test]
    fn a_plugin_is_found_on_the_child_path() {
        let dir =
            std::env::temp_dir().join(format!("zeabur-desktop-plugin-{}", std::process::id()));
        let name = if cfg!(windows) {
            "kubelogin.EXE"
        } else {
            "kubelogin"
        };
        write_plugin(&dir, name);
        let env = ChildEnv::merge(
            Vec::new(),
            &[(OsString::from("PATH"), dir.into_os_string())],
        );
        assert!(find_command("kubelogin", &env));
        assert!(!find_command("kubelogin", &ChildEnv::default()));
    }

    #[test]
    fn a_plugin_is_found_on_the_path_the_entry_sets() {
        let dir =
            std::env::temp_dir().join(format!("zeabur-desktop-execenv-{}", std::process::id()));
        let name = if cfg!(windows) {
            "kubelogin.EXE"
        } else {
            "kubelogin"
        };
        write_plugin(&dir, name);
        let exec = ExecConfig {
            command: Some("kubelogin".into()),
            env: Some(vec![HashMap::from([
                ("name".to_owned(), "PATH".to_owned()),
                ("value".to_owned(), dir.to_string_lossy().into_owned()),
            ])]),
            ..ExecConfig::default()
        };
        let info = AuthInfo {
            exec: Some(exec),
            ..AuthInfo::default()
        };
        let found = matches!(check_auth(&info, &ChildEnv::default()), Auth::Ok { .. });
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(found);
    }

    #[test]
    fn inline_credentials_need_no_referenced_file() {
        let gone = "/nonexistent/zeabur-desktop/client.pem".to_owned();
        let inline = AuthInfo {
            client_certificate: Some(gone.clone()),
            client_certificate_data: Some("Y2VydA==".into()),
            client_key: Some(gone.clone()),
            client_key_data: Some("a2V5".to_owned().into()),
            ..AuthInfo::default()
        };
        assert!(matches!(
            check_auth(&inline, &ChildEnv::default()),
            Auth::Ok { .. }
        ));
        let token = AuthInfo {
            token: Some("abc".to_owned().into()),
            token_file: Some(gone.clone()),
            ..AuthInfo::default()
        };
        assert!(matches!(
            check_auth(&token, &ChildEnv::default()),
            Auth::Ok { .. }
        ));
        let file_only = AuthInfo {
            client_key: Some(gone.clone()),
            ..AuthInfo::default()
        };
        assert!(
            matches!(check_auth(&file_only, &ChildEnv::default()), Auth::FileMissing { path } if path == gone)
        );
    }

    #[test]
    fn same_context_names_in_two_files_stay_apart() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
        let home = fixtures.join("home/.kube/config");
        let aks = fixtures.join("team/aks.yaml");
        let sources = [
            SourceRef {
                id: "default".into(),
                kind: SourceKind::Default,
                path: &home,
            },
            SourceRef {
                id: "aks".into(),
                kind: SourceKind::File,
                path: &aks,
            },
        ];
        let (views, contexts) = read_all(&sources, &ChildEnv::default());
        assert!(views.iter().all(|view| view.error.is_none()));
        let staging: Vec<_> = contexts
            .iter()
            .filter(|c| c.key.name == "staging")
            .collect();
        assert!(staging.iter().any(|c| c.key.file.ends_with("config")));
        assert!(staging.iter().any(|c| c.key.file.ends_with("aks.yaml")));
    }

    #[test]
    fn a_hash_sign_in_the_file_or_the_context_name_keeps_contexts_apart() {
        let dir = std::env::temp_dir().join(format!("zeabur-desktop-hash-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Joined with a `#`, both are `team#a#b`.
        let pairs = [("team", "a#b"), ("team#a", "b")];
        let files = pairs.map(|(file, name)| {
            let path = dir.join(file);
            let yaml = format!("contexts: [{{name: '{name}', context: {{cluster: c, user: u}}}}]");
            std::fs::write(&path, yaml).unwrap();
            path
        });
        let sources = files.each_ref().map(|path| SourceRef {
            id: path.display().to_string(),
            kind: SourceKind::File,
            path,
        });
        let (_, contexts) = read_all(&sources, &ChildEnv::default());
        std::fs::remove_dir_all(&dir).unwrap();
        let [first, second] = contexts.as_slice() else {
            panic!("expected two contexts, got {contexts:?}");
        };
        assert_ne!(first.key, second.key);
        assert_ne!(first.key.window_label(), second.key.window_label());
    }
}
