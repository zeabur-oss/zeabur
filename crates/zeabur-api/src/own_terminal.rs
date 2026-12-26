//! Terminals in the person's own terminal app, where Zeabur runs on their computer.
//!
//! | Route | What it does |
//! |---|---|
//! | `POST /api/v1/terminals` | opens one in the person's terminal app, or answers the command to copy |
//!
//! In the cluster a terminal opens in the page (see `pods::exec` and [`crate::tools`]), and this
//! route answers `400`.
//!
//! # Who may start a program
//!
//! Only Zeabur Desktop passes an [`App`], so only it can start a terminal. The local service of
//! `zeaburctl ui` has a [`Kubectl`] and no [`App`]: it answers the command.
//!
//! The page names a kind of terminal and the objects. It never sends a command. Each name is
//! checked to be a Kubernetes name, which cannot start with `-` or hold a space, and the arguments
//! are built here. An [`App`] takes them as a list, so no shell reads a value as anything but text.
//! The path of a folder is an argument of the shell in the container (see `shell_in`).
//!
//! # A server's terminal
//!
//! See `cluster/server_terminal.rs`. The pod is started here, not in the terminal, so its
//! errors reach the page. The Event that names the person is written before a terminal opens in
//! it; without the Event the pod is deleted and none opens.

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ExitStatus};

use crate::cluster::server_terminal;
use crate::error::{ApiError, Problems, read_problem};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::pods::exec;
use crate::projects::writes::terminal::read_pod;

/// How `kubectl` reaches the cluster that this service shows.
#[derive(Debug, Clone, Default)]
pub struct Kubectl {
    /// The kubeconfig file; `None` for the one `kubectl` finds itself.
    pub kubeconfig: Option<PathBuf>,
    /// The context; `None` for the current one.
    pub context: Option<String>,
    /// The address of the cluster that the page shows. `kubectl` reads the file again, and a
    /// context that points elsewhere by then must not open a terminal there.
    pub server: Option<String>,
}

/// Why an [`App`] did not do what it was asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AppError {
    /// `kubectl` is not on the person's `PATH`.
    #[error("kubectl is not installed")]
    NoKubectl,
    /// No terminal app was found.
    #[error("no terminal app was found")]
    NoTerminal,
    /// It ran and failed, with what it wrote.
    #[error("{0}")]
    Failed(String),
}

/// What an [`App`] answers once it is done; for [`App::kubectl`] the standard output.
pub type Output<'a, T = String> = Pin<Box<dyn Future<Output = Result<T, AppError>> + Send + 'a>>;

/// The programs of the person's computer. Zeabur Desktop gives one.
pub trait App: Send + Sync {
    /// Runs `kubectl` with `args` and waits for it.
    fn kubectl(&self, args: Vec<String>) -> Output<'_>;

    /// Opens the person's terminal app, which runs `kubectl` with `args`, and waits until it
    /// opened or failed. Answers the name of the
    /// app they chose when it is not installed any more and another one opened.
    ///
    /// `beside` are the arguments of a second `kubectl`, whose input ends when the first one does,
    /// also when its window is closed.
    ///
    /// # Errors
    ///
    /// When there is no `kubectl` or no terminal app, or it does not start.
    fn open(&self, args: Vec<String>, beside: Option<Vec<String>>) -> Output<'_, Option<String>>;
}

/// The person's own terminal, where Zeabur runs on their computer.
#[derive(Clone)]
pub struct OwnTerminal {
    /// How `kubectl` reaches the cluster.
    pub kubectl: Kubectl,
    /// Starts programs; `None` where the page may only show a command.
    pub app: Option<Arc<dyn App>>,
}

impl std::fmt::Debug for OwnTerminal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OwnTerminal")
            .field("kubectl", &self.kubectl)
            .field("app", &self.app.is_some())
            .finish()
    }
}

/// How terminals open where Zeabur runs on the person's computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum OwnTerminalUse {
    /// Every terminal opens in the person's terminal app.
    App,
    /// Terminals open in the page; a server's is a command to copy.
    Command,
}

impl OwnTerminal {
    /// How terminals open here.
    pub(crate) const fn used(&self) -> OwnTerminalUse {
        if self.app.is_some() {
            OwnTerminalUse::App
        } else {
            OwnTerminalUse::Command
        }
    }

    /// `rest` after the flags that name the cluster.
    fn args(&self, rest: impl IntoIterator<Item = String>) -> Vec<String> {
        let file = self
            .kubectl
            .kubeconfig
            .iter()
            .map(|file| format!("--kubeconfig={}", file.display()));
        let context = self
            .kubectl
            .context
            .iter()
            .map(|context| format!("--context={context}"));
        let server = self
            .kubectl
            .server
            .iter()
            .map(|server| format!("--server={server}"));
        file.chain(context).chain(server).chain(rest).collect()
    }

    /// Opens `kubectl` with `args`, or answers the command.
    async fn open(&self, args: Vec<String>, debug: bool) -> TerminalOpened {
        let args = self.args(args);
        let Some(app) = &self.app else {
            return command(&args, WhyCommand::Browser);
        };
        match app.open(args.clone(), None).await {
            Ok(missing_app) => TerminalOpened::Opened {
                debug,
                missing_app,
                limit_hours: None,
            },
            Err(error) => not_opened(error, &args),
        }
    }

    /// Starts the pod of the node's terminal, records who opens it and opens a terminal in it.
    /// Without an [`App`], answers a command that does both.
    async fn server(
        &self,
        cluster: &Arc<dyn Cluster>,
        node: &str,
        image: &str,
        now: Timestamp,
    ) -> Result<TerminalOpened, ApiError> {
        let by_hand = self.args(server_terminal::by_hand(node, image));
        let Some(app) = &self.app else {
            return Ok(command(&by_hand, WhyCommand::Browser));
        };
        let person = cluster
            .whoami()
            .await
            .map_err(|e| ApiError::from(e.into_problem("your identity")))?
            .username;
        // What an earlier terminal left is no reason not to open this one.
        let _swept = app.kubectl(self.args(server_terminal::sweep())).await;
        let said = match app
            .kubectl(self.args(server_terminal::start(node, image)))
            .await
        {
            Ok(said) => said,
            Err(error) => return refused(error, &by_hand),
        };
        let pod = server_terminal::started(&said)
            .ok_or_else(|| failed(format!("kubectl did not say which pod it made: {said}")))?
            .to_owned();
        let opened = async {
            let step = async |args| {
                app.kubectl(self.args(args))
                    .await
                    .map_err(|error| refused(error, &by_hand))
            };
            // First, so that a later terminal finds the pod whatever happens next.
            step(server_terminal::mark(&pod)).await?;
            let place = (server_terminal::NAMESPACE, pod.as_str());
            server_terminal::record(cluster, &person, node, place, now)
                .await
                .map_err(Err)?;
            step(server_terminal::ready(&pod)).await?;
            app.open(
                self.args(server_terminal::enter(&pod)),
                Some(self.args(server_terminal::leave(&pod))),
            )
            .await
            .map_err(|error| Ok(not_opened(error, &by_hand)))
        }
        .await;
        let remove = self.args(server_terminal::remove(&pod));
        match opened {
            Ok(missing_app) => {
                let app = Arc::clone(app);
                let ended = self.args(server_terminal::ended(&pod));
                tokio::spawn(async move {
                    // A wait that failed says nothing about the pod: the shell may be in use.
                    if app.kubectl(ended).await.is_ok() {
                        let _removed = app.kubectl(remove).await;
                    }
                });
                Ok(TerminalOpened::Opened {
                    debug: false,
                    missing_app,
                    limit_hours: Some(server_terminal::LIMIT_HOURS),
                })
            }
            Err(answer) => {
                let _removed = app.kubectl(remove).await;
                answer
            }
        }
    }
}

/// The terminal to open.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum OpenTerminal {
    /// A shell in a container; a debug container beside it when its image has none.
    Container {
        /// The project's namespace.
        project: String,
        /// The pod.
        pod: String,
        /// The container; the pod's default one when absent.
        #[serde(default)]
        container: Option<String>,
        /// The folder it starts in, an absolute path. Not for a debug container, which has files
        /// of its own.
        #[serde(default)]
        folder: Option<String>,
    },
    /// The engine's own shell in a database.
    Database {
        /// The project's namespace.
        project: String,
        /// The provider, as the list of databases has it.
        provider: String,
        /// The database.
        name: String,
        /// The member; the one that takes writes when absent.
        #[serde(default)]
        pod: Option<String>,
    },
    /// The server's own shell, as root.
    Server {
        /// The node.
        node: String,
    },
}

/// What became of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TerminalOpened {
    /// It opened in the person's terminal app.
    #[serde(rename_all = "camelCase")]
    Opened {
        /// The image has no shell, so it is in a debug container.
        debug: bool,
        /// The app the person chose is not installed any more. Another one opened.
        #[serde(skip_serializing_if = "Option::is_none")]
        missing_app: Option<String>,
        /// The hours it lasts at most, for a server's.
        #[serde(skip_serializing_if = "Option::is_none")]
        limit_hours: Option<u32>,
    },
    /// The person runs this command themself.
    Command {
        /// The command, for a shell.
        command: String,
        /// Why it was not opened.
        why: WhyCommand,
        /// What the computer said, for `notStarted`.
        #[serde(skip_serializing_if = "Option::is_none")]
        said: Option<String>,
    },
}

/// Why the person gets a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum WhyCommand {
    /// The page runs in a browser, which may not start programs.
    Browser,
    /// `kubectl` is not installed.
    NoKubectl,
    /// No terminal app was found.
    NoTerminal,
    /// The terminal app did not start.
    NotStarted,
}

/// Opens a terminal in the person's own terminal app, or answers the command to run.
#[utoipa::path(post, path = "/api/v1/terminals", tag = "pods", operation_id = "openTerminal",
    request_body = OpenTerminal,
    responses((status = 200, body = TerminalOpened),
              Problems<400>,
              Problems<403>,
              Problems<404>,
              Problems<409>))]
pub(crate) async fn open(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(request): Json<OpenTerminal>,
) -> Result<Json<TerminalOpened>, ApiError> {
    let own = state.own_terminal.clone().ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::BadRequest,
            "Zeabur runs in the cluster, so a terminal opens in the page.",
        ))
    })?;
    let shared = cluster;
    let cluster = shared.as_ref();
    let opened = match request {
        OpenTerminal::Container {
            project,
            pod,
            container,
            folder,
        } => {
            let shell = shell_in(folder)?;
            let object = read_pod(cluster, &named(&project)?, &named(&pod)?).await?;
            let container = exec::pick_container(&object, &pod, container)?;
            let debug = !has_shell(cluster, &project, &pod, &container).await?;
            let args = if debug {
                let image = &state.settings.terminal.debug_image;
                debug_args(&project, &pod, &container, image)
            } else {
                exec_args(&project, &pod, &container, &shell)
            };
            own.open(args, debug).await
        }
        OpenTerminal::Database {
            project,
            provider,
            name,
            pod,
        } => {
            let shell =
                database_shell(&state, cluster, &named(&project)?, &provider, &name).await?;
            let pod = pod.unwrap_or(shell.pod);
            let args = exec_args(&project, &named(&pod)?, &shell.container, &shell.command);
            own.open(args, false).await
        }
        OpenTerminal::Server { node } => {
            crate::cluster::require_admin(cluster, "a server terminal", server_terminal::ROOT)
                .await?;
            let image = &state.settings.terminal.debug_image;
            own.server(&shared, &named(&node)?, image, (state.clock)())
                .await?
        }
    };
    if let (Some(used), TerminalOpened::Opened { .. }) = (&state.used, &opened) {
        used(zeabur_telemetry::Feature::TerminalOpened);
    }
    Ok(Json(opened))
}

/// The command, for a terminal app that did not open.
fn not_opened(error: AppError, args: &[String]) -> TerminalOpened {
    match error {
        AppError::NoKubectl => command(args, WhyCommand::NoKubectl),
        AppError::NoTerminal => command(args, WhyCommand::NoTerminal),
        AppError::Failed(said) => TerminalOpened::Command {
            command: typed(args),
            why: WhyCommand::NotStarted,
            said: Some(said),
        },
    }
}

/// The command where the computer lacks a program; a problem otherwise.
fn refused(error: AppError, args: &[String]) -> Result<TerminalOpened, ApiError> {
    match error {
        AppError::NoKubectl => Ok(command(args, WhyCommand::NoKubectl)),
        AppError::NoTerminal => Ok(command(args, WhyCommand::NoTerminal)),
        AppError::Failed(said) => Err(failed(said)),
    }
}

fn failed(said: String) -> ApiError {
    ApiError::from(Problem::new(Kind::Conflict, said))
}

fn command(args: &[String], why: WhyCommand) -> TerminalOpened {
    TerminalOpened::Command {
        command: typed(args),
        why,
        said: None,
    }
}

/// `kubectl` with `args`, for the person to type.
fn typed(args: &[String]) -> String {
    std::iter::once("kubectl".to_owned())
        .chain(args.iter().map(|arg| quoted(arg)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `arg` as one word of the computer's shell: PowerShell on Windows, a POSIX shell elsewhere.
#[must_use]
pub fn quoted(arg: &str) -> String {
    let quote = if cfg!(windows) { "''" } else { r"'\''" };
    let plain = |c: char| c.is_ascii_alphanumeric() || "_./:=@,+-".contains(c);
    if !arg.is_empty() && arg.chars().all(plain) {
        arg.to_owned()
    } else {
        format!("'{}'", arg.replace('\'', quote))
    }
}

/// `name`, refused when it is not the name of a Kubernetes object: a DNS subdomain.
pub(crate) fn named(name: &str) -> Result<String, ApiError> {
    let part = |part: &str| {
        !part.is_empty()
            && !part.starts_with('-')
            && !part.ends_with('-')
            && part
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    if name.len() <= 253 && name.split('.').all(part) {
        Ok(name.to_owned())
    } else {
        Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            format!("{name:?} is not the name of a Kubernetes object."),
        )))
    }
}

fn words<const N: usize>(words: [&str; N]) -> Vec<String> {
    words.map(str::to_owned).to_vec()
}

fn exec_args(project: &str, pod: &str, container: &str, command: &[String]) -> Vec<String> {
    let mut args = words(["exec", "-it", "-n", project, pod, "-c", container, "--"]);
    args.extend_from_slice(command);
    args
}

/// A shell that starts in `folder`, which it gets as an argument and not as a part of its script.
fn shell_in(folder: Option<String>) -> Result<Vec<String>, ApiError> {
    let Some(folder) = folder else {
        return Ok(words(["sh"]));
    };
    if !folder.starts_with('/') || folder.chars().any(char::is_control) {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            format!("{folder:?} is not the path of a folder."),
        )));
    }
    Ok(words(["sh", "-c", "cd -- \"$1\"; exec sh", "sh", &folder]))
}

fn debug_args(project: &str, pod: &str, container: &str, image: &str) -> Vec<String> {
    words([
        "debug",
        "-it",
        "-n",
        project,
        pod,
        &format!("--image={image}"),
        &format!("--target={container}"),
        "--profile=general",
        "--",
        "sh",
    ])
}

/// Whether the container's image has a shell. The person's right to run commands is checked by
/// this too.
async fn has_shell(
    cluster: &dyn Cluster,
    project: &str,
    pod: &str,
    container: &str,
) -> Result<bool, ApiError> {
    let right = exec::exec_right(project, pod);
    let status = cluster
        .run(project, pod, container, &words(["sh", "-c", "exit 0"]), &[])
        .await
        .map_err(|e| {
            exec::exec_refusal(read_problem(e, &format!("a terminal in pod {pod}"), right))
        })?;
    Ok(status != ExitStatus::CommandNotFound)
}

async fn database_shell(
    state: &AppState,
    cluster: &dyn Cluster,
    project: &str,
    provider: &str,
    name: &str,
) -> Result<zeabur_modules::databases::DatabaseShell, ApiError> {
    let catalog = crate::cluster::catalog::current(state).await;
    let now = (state.clock)();
    crate::projects::databases::read(cluster, &catalog.components, project, now)
        .await?
        .items
        .into_iter()
        .find(|database| database.provider == provider && database.name == name)
        .and_then(|database| database.shell)
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!("There is no database named {name}."),
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(kubeconfig: &str, context: &str) -> OwnTerminal {
        OwnTerminal {
            kubectl: Kubectl {
                kubeconfig: Some(PathBuf::from(kubeconfig)),
                context: Some(context.to_owned()),
                server: Some("https://192.0.2.1:6443".to_owned()),
            },
            app: None,
        }
    }

    #[tokio::test]
    async fn paths_and_contexts_with_spaces_and_quotes_stay_one_word_each() {
        let own = own("/Users/a b/it's/config", "prod; rm -rf ~");
        let opened = own
            .open(exec_args("shop", "web-1", "web", &words(["sh"])), false)
            .await;
        assert_eq!(
            opened,
            TerminalOpened::Command {
                command: r"kubectl '--kubeconfig=/Users/a b/it'\''s/config' '--context=prod; rm -rf ~' --server=https://192.0.2.1:6443 exec -it -n shop web-1 -c web -- sh".to_owned(),
                why: WhyCommand::Browser,
                said: None,
            }
        );
    }

    #[test]
    fn a_name_that_could_be_a_flag_or_a_command_is_refused() {
        for name in [
            "-n",
            "--kubeconfig=/tmp/x",
            "a b",
            "a;b",
            "$(id)",
            "",
            "A",
            "a..b",
            "a\nb",
        ] {
            assert!(named(name).is_err(), "{name:?}");
        }
        for name in ["web-7d9f-x2x", "ip-10-0-0-1.ec2.internal", "vps-1"] {
            assert!(named(name).is_ok(), "{name:?}");
        }
    }
}
