//! `zeaburctl up`: uploads a folder to a service that builds one, and makes the service when it
//! does not exist.
//!
//! The folder is packed (`.gitignore` and `.dockerignore` applied, see [`crate::pack`]), then the
//! steps of the web interface follow: a plan asks the `Build` for an upload token, the API pushes
//! the folder to the registry with it, and a second plan names the pushed digest in the `Build`.
//! The writes are plans, applied at once because this command is the confirmation.
//!
//! The API runs in this process ([`InProcess`]), as in `zeaburctl ui`, and acts with the
//! kubeconfig through kube-apiserver: the credentials stay on this computer, and the folder goes
//! to the registry from here, through a port-forward when only the cluster reaches it
//! ([`forward`]).

use std::io::IsTerminal as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest as _, Sha256};
use zeabur_api::projects::builds::{ProjectBuild, ProjectBuilds};
use zeabur_api::projects::source_upload::{
    SourceCompletion, SourceUpload, SourceUploadStart, UploadedSource,
};
use zeabur_api::projects::writes::{ApplyRequest, ApplyResponse, PlanResponse, reviewed};
use zeabur_api::views::{ProjectDocument, ProjectList};
use zeabur_core::problem::Status;
use zeabur_kube::{Cluster, UserClient, ZeaburInfo};
use zeabur_model::Listed;
use zeabur_plan::{BuildInput, BuildMethod, BuildSource, BuiltServiceChange, Change, PlanRequest};

use crate::failure::Failure;
use crate::forward::{self, ServiceAddress};
use crate::in_process::InProcess;
use crate::output::{self, Format};
use crate::pack;

/// How long Zeabur Builder's controller may take to answer an upload token request, and to start
/// the run of a new digest.
const CONTROLLER_WAIT: Duration = Duration::from_secs(60);
/// The longest service name.
const NAME_MAX: usize = 40;
const NO_BUILDER: &str = "Zeabur Builder is not installed in this cluster, so it cannot build a folder. Nothing was uploaded. A personal install has it only when you ticked Zeabur Builder at install: otherwise deploy an image.";

/// How a new service is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Method {
    /// Zeabur Builder picks the language.
    Railpack,
    /// The Dockerfile at the top of the folder.
    Dockerfile,
}

impl Method {
    const fn upload(self) -> BuildMethod {
        match self {
            Self::Railpack => BuildMethod::Railpack,
            Self::Dockerfile => BuildMethod::Dockerfile,
        }
    }
}

/// Options of `zeaburctl up`.
#[derive(Debug, clap::Args)]
pub(crate) struct UpArgs {
    /// The folder to upload (default: the current one).
    #[arg(default_value = ".")]
    folder: PathBuf,
    /// The project the service is in (default: the namespace of the kubeconfig context). Asked
    /// for in a terminal when neither names one; without a terminal, required when you can use
    /// more than one project.
    #[arg(long)]
    project: Option<String>,
    /// The service to build. Asked for in a terminal when left out, and
    /// required without one. It is made when it does not exist.
    #[arg(long)]
    service: Option<String>,
    /// The kubeconfig context to use (default: the current one).
    #[arg(long)]
    context: Option<String>,
    /// For a new service: how it is built.
    #[arg(long, value_enum, default_value_t = Method::Railpack)]
    method: Method,
    /// For a new service: the port the app listens on. Without one the service takes no
    /// connections.
    #[arg(long)]
    port: Option<u16>,
    /// Make a missing service without asking. Without a terminal, a missing service is made only
    /// with this flag.
    #[arg(short, long)]
    yes: bool,
}

/// Asks the person a question and gives the answer; `None` where nobody can be asked.
type Ask<'a> = Option<&'a mut Prompt<'a>>;
type Prompt<'a> = dyn FnMut(&str) -> Option<String> + Send + 'a;

fn answer(ask: &mut Prompt<'_>, question: &str) -> Result<String, Failure> {
    ask(question).ok_or_else(|| Failure::failed("Cancelled."))
}

/// What the person chose with the options, for a service that may be new.
#[derive(Debug, Clone)]
struct Target {
    project: Option<String>,
    service: Option<String>,
    method: Method,
    port: Option<u16>,
    yes: bool,
    /// The folder's name, for a suggested service name.
    folder_name: String,
}

/// What `up` started, as `--output json` prints it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Started {
    /// The project.
    project: String,
    /// The service.
    service: String,
    /// The digest of the uploaded archive, which is the revision of the `BuildRun`.
    digest: String,
    /// The `BuildRun` that builds the digest; none when Zeabur Builder did not start one within
    /// [`CONTROLLER_WAIT`].
    build_run: Option<RunReference>,
}

/// A `BuildRun`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct RunReference {
    name: String,
    namespace: String,
}

pub(crate) async fn run(args: &UpArgs, format: Format) -> Result<(), Failure> {
    let interactive = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    if !interactive && args.service.is_none() {
        return Err(missing_service());
    }
    let packed = pack::pack(&args.folder).map_err(|e| Failure::failed(e.to_string()))?;
    output::info(&format!(
        "Packed {} files, {} KiB.",
        packed.files,
        packed.bytes.len() >> 10
    ));
    if packed.skipped > 0 {
        output::info(&format!(
            "Left out {} special files that cannot go in the archive.",
            packed.skipped
        ));
    }
    let client = UserClient::from_kubeconfig(args.context.as_deref())
        .await
        .map_err(|e| Failure::cannot_check(e.to_string()))?;
    // A cluster without Zeabur has no zeabur-info.
    let info = client.zeabur_info().await.unwrap_or_default();
    let api = local(client, &info).await?;
    let target = Target {
        project: args.project.clone().or_else(|| {
            let namespace = zeabur_kube::kubeconfig_namespace(args.context.as_deref())?;
            output::info(&format!(
                "Using project {namespace}, the namespace of the kubeconfig context."
            ));
            Some(namespace)
        }),
        service: args.service.clone(),
        method: args.method,
        port: args.port,
        yes: args.yes,
        folder_name: folder_name(&args.folder),
    };
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut ask = output::ask;
    let ask: Ask<'_> = interactive.then_some(&mut ask);
    let started = deploy(
        &api,
        &target,
        packed.bytes,
        &format!("up-{nanos}"),
        Timing {
            poll: Duration::from_secs(1),
            wait: CONTROLLER_WAIT,
        },
        ask,
    )
    .await?;
    let Started {
        service, build_run, ..
    } = &started;
    match build_run {
        Some(run) => output::info(&format!(
            "Uploaded. {service} is building the new folder in BuildRun {}.",
            run.name
        )),
        None => output::info(&format!(
            "Uploaded. Zeabur Builder has not started a BuildRun for {service} yet."
        )),
    }
    if format == Format::Json {
        let json = serde_json::to_string_pretty(&started)
            .map_err(|error| Failure::failed(error.to_string()))?;
        output::report(&format!("{json}\n"));
    }
    Ok(())
}

/// The API in this process, acting with the kubeconfig. The registry Zeabur publishes is reached
/// through a port-forward when it is a Service.
async fn local(client: UserClient, info: &ZeaburInfo) -> Result<Zeabur, Failure> {
    builder_installed(&client).await?;
    let mut settings = zeabur_api::Settings::default();
    settings.builds.registry.clone_from(&info.registry);
    if let Some(service) = info.registry.as_deref().and_then(ServiceAddress::parse) {
        let port = forward::start(client.clone(), &service, 0)
            .await
            .map_err(|e| Failure::failed(format!("{e} A Developer of any project has these rights. If you are one, ask an admin to save your access again.")))?;
        settings.upload_address = Some(format!("https://127.0.0.1:{port}"));
    }
    Ok(Zeabur(InProcess::with_client(client, settings)))
}

async fn builder_installed(cluster: &dyn Cluster) -> Result<(), Failure> {
    let served = cluster
        .served_resources()
        .await
        .map_err(|e| Failure::from_problem(&e.into_problem("the resources the cluster serves")))?;
    if served
        .iter()
        .any(|r| r.group == "builder.zeabur.com" && r.resource == "builds")
    {
        Ok(())
    } else {
        Err(Failure::failed(NO_BUILDER))
    }
}

/// Zeabur's API in this process, with its problems as the terminal shows them.
#[derive(Debug)]
struct Zeabur(InProcess);

impl Zeabur {
    async fn get<T: DeserializeOwned>(&self, path_and_query: &str) -> Result<T, Failure> {
        self.0
            .get(path_and_query)
            .await
            .map_err(|problem| Failure::from_problem(&problem))
    }

    async fn post<B: Serialize + Sync, T: DeserializeOwned>(
        &self,
        path_and_query: &str,
        body: &B,
    ) -> Result<T, Failure> {
        self.0
            .post(path_and_query, body)
            .await
            .map_err(|problem| Failure::from_problem(&problem))
    }

    async fn put_bytes<T: DeserializeOwned>(
        &self,
        path_and_query: &str,
        bytes: Vec<u8>,
    ) -> Result<T, Failure> {
        self.0
            .put_bytes(path_and_query, bytes)
            .await
            .map_err(|problem| Failure::from_problem(&problem))
    }
}

/// How often and how long to ask for the upload token.
#[derive(Debug, Clone, Copy)]
struct Timing {
    poll: Duration,
    wait: Duration,
}

/// The name of the folder `path` is, as a service name: lower case letters, digits and hyphens,
/// starting with a letter.
fn folder_name(path: &Path) -> String {
    let name = std::fs::canonicalize(path)
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    let mut slug = String::new();
    for c in name.chars() {
        let c = if c.is_ascii_lowercase() || c.is_ascii_digit() {
            c
        } else {
            '-'
        };
        if c == '-' && slug.ends_with('-') {
            continue;
        }
        slug.push(c);
    }
    let slug = slug.trim_start_matches(|c: char| !c.is_ascii_lowercase());
    let slug: String = slug.chars().take(NAME_MAX - 3).collect();
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        "app".to_owned()
    } else {
        slug.to_owned()
    }
}

/// Without a terminal nobody can be asked for the service's name.
fn missing_service() -> Failure {
    Failure::needs_input("Name the service with --service.")
}

fn named<'a>(builds: &'a ProjectBuilds, name: &str) -> Option<&'a ProjectBuild> {
    builds.builds.iter().find(|b| b.build.name == name)
}

async fn plan_and_apply(api: &Zeabur, project: &str, changes: Vec<Change>) -> Result<(), Failure> {
    let planned: PlanResponse = api
        .post(
            &format!("/api/v1/projects/{project}/plan"),
            &PlanRequest {
                changes: changes.clone(),
            },
        )
        .await?;
    api.post::<_, ApplyResponse>(
        &format!("/api/v1/projects/{project}/apply"),
        &ApplyRequest {
            changes,
            resume: Vec::new(),
            writes: reviewed(&planned.plan),
            via: None,
        },
    )
    .await?;
    Ok(())
}

/// The projects the person may put a service in.
async fn projects(api: &Zeabur) -> Result<Vec<String>, Failure> {
    let list: ProjectList = api.get("/api/v1/projects").await?;
    Ok(list
        .items
        .into_iter()
        .filter(|p| p.adopted && !p.deleting)
        .map(|p| p.name)
        .collect())
}

async fn choose_project(
    api: &Zeabur,
    given: Option<&str>,
    ask: &mut Ask<'_>,
) -> Result<String, Failure> {
    let names = projects(api).await?;
    let list = names.join(", ");
    if let Some(project) = given {
        return if names.iter().any(|n| n == project) {
            Ok(project.to_owned())
        } else {
            Err(Failure::failed(format!(
                "{project} is not a project you can use. Projects: {list}."
            )))
        };
    }
    match (names.as_slice(), ask.as_mut()) {
        ([], _) => Err(Failure::failed("You have no project to put a service in.")),
        ([only], _) => Ok(only.clone()),
        (_, None) => Err(Failure::needs_input(format!(
            "Name the project with --project. Projects: {list}."
        ))),
        (_, Some(ask)) => {
            let menu = names
                .iter()
                .enumerate()
                .map(|(i, n)| format!("  {}  {n}", i + 1))
                .collect::<Vec<_>>()
                .join("\n");
            let answer = answer(
                *ask,
                &format!("Projects:\n{menu}\nProject (number or name): "),
            )?;
            let answer = answer.trim();
            answer
                .parse::<usize>()
                .ok()
                .and_then(|n| names.get(n.checked_sub(1)?))
                .or_else(|| names.iter().find(|n| *n == answer))
                .cloned()
                .ok_or_else(|| Failure::failed(format!("{answer:?} is not one of: {list}.")))
        }
    }
}

fn choose_service(target: &Target, ask: &mut Ask<'_>) -> Result<String, Failure> {
    if let Some(service) = &target.service {
        return Ok(service.clone());
    }
    let Some(ask) = ask.as_mut() else {
        return Err(missing_service());
    };
    let suggested = &target.folder_name;
    let answer = answer(*ask, &format!("Service name [{suggested}]: "))?;
    let answer = answer.trim();
    Ok(if answer.is_empty() {
        suggested.clone()
    } else {
        answer.to_owned()
    })
}

/// Makes the service `name` in `project`: one change, which Zeabur turns into the objects the
/// web interface makes.
async fn create_service(
    api: &Zeabur,
    project: &str,
    name: &str,
    target: &Target,
    request: &str,
) -> Result<(), Failure> {
    let change = BuiltServiceChange {
        name: name.to_owned(),
        port: target.port,
        host: None,
        variables: Vec::new(),
        security: None,
        start_command: None,
        build: BuildInput {
            source: BuildSource::Upload {
                request: request.to_owned(),
            },
            method: target.method.upload(),
            directory: None,
            dockerfile: None,
            build_variables: Vec::new(),
        },
    };
    plan_and_apply(api, project, vec![Change::CreateBuiltService(change)]).await
}

fn upload_build<'a>(
    document: &ProjectDocument,
    builds: &'a ProjectBuilds,
    service: &str,
) -> Result<Option<&'a ProjectBuild>, Failure> {
    if let Some(error) = document.errors.iter().find(|error| {
        matches!(
            error.resource().as_str(),
            "deployments.apps"
                | "statefulsets.apps"
                | "daemonsets.apps"
                | "jobs.batch"
                | "cronjobs.batch"
        )
    }) {
        let list = error.resource();
        let next = if error.code == 403 {
            format!("Ask a project administrator for permission to list {list}.")
        } else {
            format!("The cluster returned {}. Retry the upload.", error.code)
        };
        return Err(Failure::failed(format!(
            "Couldn't list {list} to check the service name {service}. Nothing was uploaded. {next}"
        )));
    }
    let mut services = document
        .project
        .services
        .iter()
        .filter(|s| s.workload.name == service);
    let Some(found) = services.next() else {
        return Ok(None);
    };
    let mut sources = found.build_sources.values();
    let first = sources.next().and_then(|s| s.build.as_deref());
    if services.next().is_some() || first.is_none() || sources.any(|s| s.build.as_deref() != first)
    {
        return Err(Failure::failed(format!(
            "Can't tell which source to use for {service}. Check Source in Settings."
        )));
    }
    first
        .and_then(|name| named(builds, name))
        .map(Some)
        .ok_or_else(|| Failure::failed(format!("Couldn't read the source of {service}.")))
}

/// Chooses the project and the service, makes the service when it is missing, then pushes the
/// folder, names its digest and waits for the run that builds it.
async fn deploy(
    api: &Zeabur,
    target: &Target,
    folder: Vec<u8>,
    request: &str,
    timing: Timing,
    mut ask: Ask<'_>,
) -> Result<Started, Failure> {
    let project = choose_project(api, target.project.as_deref(), &mut ask).await?;
    let project = project.as_str();
    let builds: ProjectBuilds = api
        .get(&format!("/api/v1/projects/{project}/builds"))
        .await?;
    if builds.error.as_ref().is_some_and(Status::is_not_found) {
        return Err(Failure::failed(NO_BUILDER));
    }
    let service = choose_service(target, &mut ask)?;
    let service = service.as_str();
    let document: ProjectDocument = api.get(&format!("/api/v1/projects/{project}")).await?;
    let existing = upload_build(&document, &builds, service)?;
    let build_name = existing.map_or(service, |b| b.build.name.as_str());
    match existing {
        Some(build) if !build.build.archive => {
            return Err(Failure::failed(format!(
                "{service} builds from Git. Pick another name to make a service from a folder."
            )));
        }
        Some(_) => {
            output::info("Asking for an upload token.");
            plan_and_apply(
                api,
                project,
                vec![Change::UploadToken {
                    build: build_name.to_owned(),
                    request: request.to_owned(),
                }],
            )
            .await?;
        }
        None => {
            if !target.yes {
                let Some(ask) = ask.as_mut() else {
                    return Err(Failure::needs_input(format!(
                        "{service} does not exist in {project}. To make it, add --yes."
                    )));
                };
                let answer = answer(
                    *ask,
                    &format!("{service} does not exist in {project}. Make it? [Y/n] "),
                )?;
                if !matches!(answer.to_ascii_lowercase().as_str(), "" | "y" | "yes") {
                    return Err(Failure::failed(format!("{service} was not made.")));
                }
            }
            output::info(&format!("Making {service} in {project}."));
            create_service(api, project, service, target, request).await?;
        }
    }
    wait_for_token(api, project, build_name, request, timing).await?;
    output::info("Uploading.");
    let uploaded = push_folder(api, project, build_name, request, &folder).await?;
    plan_and_apply(
        api,
        project,
        vec![Change::ArchiveDigest {
            build: build_name.to_owned(),
            digest: uploaded.digest.clone(),
            request: request.to_owned(),
        }],
    )
    .await?;
    let build_run = wait_for_run(api, project, build_name, &uploaded.digest, timing).await;
    Ok(Started {
        project: project.to_owned(),
        service: service.to_owned(),
        digest: uploaded.digest,
        build_run,
    })
}

/// Sends `folder` to the registry in chunks, as the web interface does.
async fn push_folder(
    api: &Zeabur,
    project: &str,
    build: &str,
    request: &str,
    folder: &[u8],
) -> Result<UploadedSource, Failure> {
    let source = format!("/api/v1/projects/{project}/builds/{build}/source");
    let SourceUploadStart {
        mut upload,
        chunk_size,
    } = api
        .post(&format!("{source}/uploads?request={request}"), &())
        .await?;
    let mut start = 0;
    for chunk in folder.chunks(chunk_size.max(1)) {
        let query = form_urlencoded::Serializer::new(String::new())
            .append_pair("request", request)
            .append_pair("upload", &upload)
            .append_pair("start", &start.to_string())
            .finish();
        let next: SourceUpload = api
            .put_bytes(&format!("{source}/uploads/chunk?{query}"), chunk.to_vec())
            .await?;
        upload = next.upload;
        start += chunk.len();
    }
    let completion = SourceCompletion {
        request: request.to_owned(),
        upload,
        digest: format!("sha256:{}", hex::encode(Sha256::digest(folder))),
        size: folder.len() as u64,
    };
    api.post(&source, &completion).await
}

/// The `BuildRun` of `service` whose revision is `digest`: the controller starts one for a new
/// digest, and the same digest again keeps its run. The digest is already applied, so a failed
/// or slow read only leaves the run unknown, and the wait ends at `timing.wait`.
async fn wait_for_run(
    api: &Zeabur,
    project: &str,
    service: &str,
    digest: &str,
    timing: Timing,
) -> Option<RunReference> {
    let deadline = tokio::time::Instant::now() + timing.wait;
    loop {
        let read = tokio::time::timeout_at(
            deadline,
            api.get::<ProjectBuilds>(&format!("/api/v1/projects/{project}/builds")),
        )
        .await
        .unwrap_or_else(|_| Err(Failure::unreachable("the read took longer than the wait")));
        let runs = match read {
            Ok(builds) => match builds.runs {
                Listed::Items(runs) => Ok(runs),
                Listed::Error(error) => Err(error.to_string()),
            },
            Err(failure) => Err(failure.detail),
        };
        let found = runs.as_ref().ok().and_then(|runs| {
            runs.iter()
                .find(|r| r.run.build == service && r.run.revision.as_deref() == Some(digest))
        });
        if let Some(found) = found {
            return Some(RunReference {
                name: found.run.name.clone(),
                namespace: project.to_owned(),
            });
        }
        if tokio::time::Instant::now() >= deadline {
            if let Err(why) = runs {
                output::info(&format!("cannot find the BuildRun: {why}"));
            }
            return None;
        }
        tokio::time::sleep(timing.poll).await;
    }
}

async fn wait_for_token(
    api: &Zeabur,
    project: &str,
    service: &str,
    request: &str,
    timing: Timing,
) -> Result<(), Failure> {
    let deadline = tokio::time::Instant::now() + timing.wait;
    loop {
        let builds: ProjectBuilds = api
            .get(&format!("/api/v1/projects/{project}/builds"))
            .await?;
        let answered = named(&builds, service)
            .and_then(|b| b.build.upload_request.as_deref())
            .is_some_and(|asked| asked == request);
        if answered {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            let not_allowed = named(&builds, service)
                .and_then(|b| b.build.problem.as_ref())
                .is_some_and(|p| p.reason.as_deref() == Some("NamespaceNotAllowed"));
            return Err(Failure::failed(if not_allowed {
                "An administrator must allow builds in this project first, under Suggestions on \
                 the cluster page. Then upload again."
            } else {
                "Zeabur Builder did not answer the upload token request."
            }));
        }
        tokio::time::sleep(timing.poll).await;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use axum::Router;
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse as _;
    use serde_json::{Value, json};
    use zeabur_api::access::SingleCluster;
    use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects, ServedResource, WriteBody};

    use super::*;

    const TOKEN_REQUEST: &str = "builder.zeabur.com/upload-token-request";
    /// `builds.registry`, which the upload Secret names too.
    const REGISTRY: &str = "registry.test:5000";

    /// A registry that takes everything and says where to go on.
    async fn registry() -> String {
        let router = Router::new().fallback(|request: axum::extract::Request| async move {
            let path = request.uri().path().to_owned();
            if request.method() == "PUT" {
                StatusCode::CREATED.into_response()
            } else {
                (
                    StatusCode::ACCEPTED,
                    [(header::LOCATION, format!("{path}x"))],
                )
                    .into_response()
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        tokio::spawn(async move { axum::serve(listener, router).await });
        address
    }

    fn namespace(name: &str) -> Namespace {
        serde_json::from_value(
            json!({"metadata": {"name": name, "labels": {"zeabur.com/project": "true"}}}),
        )
        .unwrap()
    }

    /// Two projects, `shop` and `blog`, and the upload Secret `site-upload`.
    fn cluster() -> MemoryCluster {
        let cluster = MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: Vec::new(),
                ..Identity::default()
            },
            namespaces: vec![namespace("shop"), namespace("blog")],
            objects: ["shop", "blog"]
                .into_iter()
                .map(|name| {
                    (
                        name.to_owned(),
                        NamespaceObjects {
                            namespace: name.to_owned(),
                            ..NamespaceObjects::default()
                        },
                    )
                })
                .collect(),
            ..State::default()
        });
        let config = json!({"auths": {REGISTRY: {"registrytoken": "t"}}}).to_string();
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "builder.zeabur.com",
                "v1alpha1",
                "builds",
                "Build",
                true,
            ));
            s.served.push(ServedResource::readable(
                "builder.zeabur.com",
                "v1alpha1",
                "buildruns",
                "BuildRun",
                true,
            ));
            s.secret_values.insert(
                "shop/site-upload".to_owned(),
                BTreeMap::from([
                    ("token".to_owned(), b"t".to_vec()),
                    (".dockerconfigjson".to_owned(), config.into_bytes()),
                ]),
            );
        });
        cluster
    }

    fn with_build(cluster: &MemoryCluster, source: &Value) {
        cluster.update(|s| {
            s.objects.get_mut("shop").unwrap().deployments.push(serde_json::from_value(json!({
                "metadata":{"name":"site","namespace":"shop"},
                "spec":{"selector":{"matchLabels":{"app":"site"}},"template":{"spec":{
                    "containers":[{"name":"app","image":"example/site:latest"}]}}}
            })).unwrap());
            s.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
                    "metadata": {"name": "site", "namespace": "shop", "resourceVersion": "7",
                        "generation": 1},
                    "spec": {"builderRef": "railpack", "source": source, "output":{"image":"example/site"}},
                    "status": {"uploadToken": {"request": "up-1", "secretName": "site-upload",
                        "expiresAt": "2099-01-01T00:00:00Z"}}
                }))
                .unwrap(),
            );
        });
    }

    /// Zeabur Builder's controller: answers the request a `Build` asks with, and starts a
    /// `BuildRun` for a new archive digest.
    fn controller(cluster: &MemoryCluster) {
        let cluster = cluster.clone();
        tokio::spawn(async move {
            loop {
                cluster.update(|s| {
                    let mut runs = Vec::new();
                    for build in &s.dynamic {
                        let digest = &build.data["spec"]["source"]["archive"]["digest"];
                        let started = s
                            .dynamic
                            .iter()
                            .any(|o| o.data["spec"]["revision"] == *digest);
                        if digest.is_string() && !started {
                            runs.push(
                                serde_json::from_value(json!({
                                    "apiVersion": "builder.zeabur.com/v1alpha1",
                                    "kind": "BuildRun",
                                    "metadata": {"name": "site-run1", "namespace": "shop",
                                        "creationTimestamp": "2026-12-18T00:00:00Z"},
                                    "spec": {"buildRef": "site", "revision": digest},
                                    "status": {"phase": "Pending"}
                                }))
                                .unwrap(),
                            );
                        }
                    }
                    s.dynamic.extend(runs);
                    for build in &mut s.dynamic {
                        let request = build
                            .metadata
                            .annotations
                            .as_ref()
                            .and_then(|a| a.get(TOKEN_REQUEST))
                            .cloned();
                        if let Some(request) = request {
                            build.data["status"] = json!({"uploadToken": {"request": request,
                                "secretName": "site-upload",
                                "expiresAt": "2099-01-01T00:00:00Z"}});
                        }
                    }
                });
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        });
    }

    fn router(cluster: &MemoryCluster, upload_address: Option<String>) -> Router {
        let settings = zeabur_api::Settings {
            builds: zeabur_api::settings::BuildSettings {
                registry: Some(REGISTRY.to_owned()),
            },
            upload_address,
            // No test reads the network.
            template_fetch: false,
            ..zeabur_api::Settings::default()
        };
        zeabur_api::router_with(
            Arc::new(SingleCluster(Arc::new(cluster.clone()))),
            zeabur_api::Options {
                settings,
                ..zeabur_api::Options::local()
            },
        )
    }

    /// The API of `cluster` in this process, as `up` runs it.
    fn local(cluster: &MemoryCluster) -> Zeabur {
        Zeabur(InProcess::new(router(cluster, None)))
    }

    /// The same, with a registry that runs in this process behind the port-forward.
    async fn uploading(cluster: &MemoryCluster) -> Zeabur {
        let address = format!("http://{}", registry().await);
        Zeabur(InProcess::new(router(cluster, Some(address))))
    }

    /// `up` stops before it uploads anything when the cluster has no Zeabur Builder.
    #[tokio::test]
    async fn up_stops_without_zeabur_builder() {
        let bare = MemoryCluster::new(State::default());
        let error = builder_installed(&bare).await.unwrap_err().detail;
        assert!(error.contains("Zeabur Builder") && error.contains("Nothing was uploaded"));
        assert!(bare.inspect(|s| s.writes.is_empty()).unwrap());
        builder_installed(&cluster()).await.unwrap();
    }

    /// A missing service is made, and the folder goes up, all through the API in this process.
    #[tokio::test]
    async fn the_service_is_made_and_the_folder_uploaded_in_this_process() {
        let cluster = cluster();
        controller(&cluster);
        let mut wanted = target(Some("shop"), Some("site"));
        wanted.yes = true;
        let api = uploading(&cluster).await;
        let started = deploy(&api, &wanted, vec![7; 100], "up-5", QUICK, None)
            .await
            .unwrap();
        assert!(created(&cluster, "\"Build\"")[0].contains("up-5"));
        assert!(started.digest.starts_with("sha256:"), "{}", started.digest);
        assert_eq!(
            serde_json::to_value(&started).unwrap(),
            json!({"project": "shop", "service": "site", "digest": started.digest,
                "buildRun": {"name": "site-run1", "namespace": "shop"}})
        );
        assert!(
            patches(&cluster)
                .iter()
                .any(|p| p.contains("/spec/source/archive") && p.contains("sha256:"))
        );
    }

    fn target(project: Option<&str>, service: Option<&str>) -> Target {
        Target {
            project: project.map(str::to_owned),
            service: service.map(str::to_owned),
            method: Method::Railpack,
            port: None,
            yes: false,
            folder_name: "my-app".to_owned(),
        }
    }

    const QUICK: Timing = Timing {
        poll: Duration::from_millis(5),
        wait: Duration::from_secs(5),
    };

    fn patches(cluster: &MemoryCluster) -> Vec<String> {
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        writes
            .iter()
            .filter_map(|w| match &w.body {
                WriteBody::JsonPatch(operations) => Some(operations.to_string()),
                WriteBody::Create(_)
                | WriteBody::CreateAs { .. }
                | WriteBody::MergePatch(_)
                | WriteBody::Apply(_)
                | WriteBody::ApplyAs { .. }
                | WriteBody::EphemeralContainers(_)
                | WriteBody::Delete(_) => None,
            })
            .collect()
    }

    fn created(cluster: &MemoryCluster, kind: &str) -> Vec<String> {
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        writes
            .iter()
            .filter_map(|w| match &w.body {
                WriteBody::Create(object) if object.to_string().contains(kind) => {
                    Some(object.to_string())
                }
                WriteBody::Create(_)
                | WriteBody::CreateAs { .. }
                | WriteBody::JsonPatch(_)
                | WriteBody::MergePatch(_)
                | WriteBody::Apply(_)
                | WriteBody::ApplyAs { .. }
                | WriteBody::EphemeralContainers(_)
                | WriteBody::Delete(_) => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn an_upload_to_a_project_without_build_permission_says_who_can_allow_it() {
        let cluster = cluster();
        with_build(&cluster, &json!({"type": "archive", "archive": {}}));
        cluster.update(|s| {
            let build = s
                .dynamic
                .iter_mut()
                .find(|o| o.data["spec"]["builderRef"] == "railpack");
            build.unwrap().data["status"] = json!({"conditions": [{"type": "SourceReady",
                "status": "False", "reason": "NamespaceNotAllowed", "message": "bind the role",
                "lastTransitionTime": "2026-12-18T00:00:00Z"}]});
        });
        let timing = Timing {
            poll: Duration::from_millis(5),
            wait: Duration::from_millis(20),
        };
        let refused = wait_for_token(&local(&cluster), "shop", "site", "up-2", timing)
            .await
            .unwrap_err();
        assert!(
            refused
                .detail
                .contains("An administrator must allow builds"),
            "{}",
            refused.detail
        );
    }

    /// The digest is applied before the run is looked up, so a read that fails then leaves the
    /// run unknown instead of failing the upload.
    #[tokio::test]
    async fn a_failed_read_after_the_upload_leaves_the_run_unknown() {
        let cluster = cluster();
        let api = local(&cluster);
        let run = wait_for_run(
            &api,
            "gone",
            "site",
            "sha256:00",
            Timing {
                poll: Duration::from_millis(5),
                wait: Duration::from_millis(20),
            },
        )
        .await;
        assert_eq!(run, None);
    }

    /// The `BuildRun`s may be unreadable for a moment, so the wait goes on until its deadline.
    #[tokio::test]
    async fn a_run_list_that_reads_again_is_still_found() {
        let cluster = cluster();
        with_build(&cluster, &json!({"archive": {"digest": "sha256:00"}}));
        controller(&cluster);
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("buildruns.builder.zeabur.com".to_owned());
        });
        let api = local(&cluster);
        let timing = Timing {
            poll: Duration::from_millis(5),
            // The first request parses the catalog, which takes seconds in a debug build.
            wait: Duration::from_secs(60),
        };
        let readable = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            cluster.update(|s| s.forbidden_in_namespaces.clear());
        };
        let (run, ()) = tokio::join!(
            wait_for_run(&api, "shop", "site", "sha256:00", timing),
            readable
        );
        assert_eq!(run.map(|run| run.name).as_deref(), Some("site-run1"));
    }

    /// A service that exists gets a token request, the folder, and the digest it was given, in
    /// that order; both writes are plans of the API.
    #[tokio::test]
    async fn the_folder_goes_up_in_the_order_the_server_expects() {
        let cluster = cluster();
        with_build(&cluster, &json!({"type": "archive", "archive": {}}));
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("pods".into());
            s.objects.get_mut("shop").unwrap().deployments[0]
                .metadata
                .name = Some("worker".into());
        });
        let api = uploading(&cluster).await;
        let started = deploy(
            &api,
            &target(Some("shop"), Some("worker")),
            vec![7; 100],
            "up-1",
            Timing {
                poll: Duration::from_millis(5),
                wait: Duration::from_millis(100),
            },
            None,
        )
        .await
        .unwrap();
        assert_eq!(started.service, "worker");
        assert_eq!(started.build_run, None, "no controller starts a run");
        let patches = patches(&cluster);
        assert_eq!(patches.len(), 2, "{patches:?}");
        assert!(patches[0].contains("upload-token-request") && patches[0].contains("up-1"));
        assert!(patches[1].contains("/spec/source/archive") && patches[1].contains("sha256:"));
    }

    #[tokio::test]
    async fn an_unread_workload_list_stops_creation_and_upload() {
        for existing in [false, true] {
            let cluster = cluster();
            if existing {
                with_build(&cluster, &json!({"type":"archive","archive":{}}));
            }
            cluster.update(|s| {
                s.forbidden_in_namespaces.insert("statefulsets.apps".into());
            });
            let mut yes = target(Some("shop"), Some("site"));
            yes.yes = true;
            let failure = deploy(&local(&cluster), &yes, vec![7; 100], "up-1", QUICK, None)
                .await
                .unwrap_err();
            assert!(
                failure.detail.contains("list statefulsets.apps"),
                "{failure:?}"
            );
            assert!(failure.detail.contains("administrator"), "{failure:?}");
            assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());
        }
    }

    #[tokio::test]
    async fn an_ambiguous_upload_writes_nothing() {
        let cluster = cluster();
        with_build(&cluster, &json!({"type":"archive","archive":{}}));
        cluster.update(|s| {
            let mut other = s.dynamic[0].clone();
            other.metadata.name = Some("other".into());
            s.dynamic.push(other);
            s.dynamic[0]
                .data
                .pointer_mut("/status")
                .unwrap()
                .as_object_mut()
                .unwrap()
                .insert("latestImage".into(), json!("example/site:v1@sha256:abc"));
            let deployment = &mut s.objects.get_mut("shop").unwrap().deployments[0];
            let template = &mut deployment.spec.as_mut().unwrap().template;
            template.spec.as_mut().unwrap().containers[0].image =
                Some("example/site:v1@sha256:abc".into());
            s.forbidden_in_namespaces
                .insert("buildruns.builder.zeabur.com".into());
        });
        let api = local(&cluster);
        let failure = deploy(
            &api,
            &target(Some("shop"), Some("site")),
            vec![7; 100],
            "up-1",
            QUICK,
            None,
        )
        .await
        .unwrap_err();
        assert!(failure.detail.contains("Source in Settings"));
        assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());
    }

    /// A service that builds from Git has no upload, and nothing is written.
    #[tokio::test]
    async fn a_service_from_git_is_refused_before_anything_is_written() {
        let cluster = cluster();
        with_build(
            &cluster,
            &json!({"type": "git", "git": {"url": "https://example.com/a/b"}}),
        );
        let api = local(&cluster);
        let error = deploy(
            &api,
            &target(Some("shop"), Some("site")),
            vec![7; 10],
            "up-1",
            QUICK,
            None,
        )
        .await
        .unwrap_err()
        .detail;
        assert!(error.contains("Git"), "{error}");
        assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());
    }

    /// A service that does not exist is made with its port and a Build that asks for the token,
    /// then the folder goes up to it, with no question where `--yes` says it.
    #[tokio::test]
    async fn a_missing_service_is_made_and_then_uploaded() {
        let cluster = cluster();
        controller(&cluster);
        let api = uploading(&cluster).await;
        let mut wanted = target(Some("shop"), Some("site"));
        wanted.port = Some(8080);
        wanted.yes = true;
        deploy(&api, &wanted, vec![7; 100], "up-2", QUICK, None)
            .await
            .unwrap();
        let builds = created(&cluster, "\"Build\"");
        assert_eq!(builds.len(), 1, "{builds:?}");
        assert!(builds[0].contains("up-2") && builds[0].contains(&format!("{REGISTRY}/shop/site")));
        assert!(builds[0].contains("\"archive\""));
        assert!(
            created(&cluster, "\"Deployment\"")
                .iter()
                .any(|d| d.contains(&format!("{REGISTRY}/shop/site:pending")))
        );
        assert!(
            created(&cluster, "\"Service\"")
                .iter()
                .any(|d| d.contains("8080"))
        );
        let patches = patches(&cluster);
        assert!(
            patches
                .iter()
                .any(|p| p.contains("/spec/source/archive") && p.contains("sha256:")),
            "{patches:?}"
        );
    }

    /// Without a terminal, a missing project, name or `--yes` needs the person: the error names
    /// the flag, and nothing is written. A project that is not there is a failure.
    #[tokio::test]
    async fn without_a_terminal_a_missing_decision_names_the_flag() {
        let cluster = cluster();
        let api = local(&cluster);
        let attempt = |project: Option<&'static str>, service: Option<&'static str>| {
            let api = &api;
            async move {
                deploy(api, &target(project, service), vec![7], "up-3", QUICK, None)
                    .await
                    .unwrap_err()
            }
        };
        let error = attempt(None, Some("site")).await;
        assert_eq!(error.kind, crate::failure::Kind::NeedsInput);
        assert!(
            error.detail.contains("--project") && error.detail.contains("shop"),
            "{error:?}"
        );
        let error = attempt(Some("shop"), None).await;
        assert_eq!(error.kind, crate::failure::Kind::NeedsInput);
        assert!(error.detail.contains("--service"), "{error:?}");
        let error = attempt(Some("shop"), Some("site")).await;
        assert_eq!(error.kind, crate::failure::Kind::NeedsInput);
        assert!(error.detail.contains("--yes"), "{error:?}");
        let error = attempt(Some("nowhere"), Some("site")).await;
        assert_eq!(error.kind, crate::failure::Kind::Failed);
        assert!(
            error.detail.contains("nowhere") && error.detail.contains("blog"),
            "{error:?}"
        );
        assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());
    }

    #[tokio::test]
    async fn end_of_input_cancels_at_each_question() {
        let cluster = cluster();
        let api = local(&cluster);
        for answers in [vec![], vec!["2"], vec!["2", ""]] {
            let mut lines = answers.into_iter();
            let mut ask = |_: &str| lines.next().map(str::to_owned);
            let error = deploy(
                &api,
                &target(None, None),
                vec![7],
                "up-end",
                QUICK,
                Some(&mut ask),
            )
            .await
            .unwrap_err();
            assert_eq!(error.kind.exit_code(), 2);
            assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());
            assert!(error.detail.contains("Cancelled"));
        }
    }

    /// In a terminal the project is picked from the list and the name defaults to the folder's;
    /// saying no to making the service writes nothing.
    #[tokio::test]
    async fn in_a_terminal_the_person_picks_the_project_and_may_decline() {
        let cluster = cluster();
        let api = local(&cluster);
        for reply in ["n", "cancel", "q", "yesterday", " ", "yes "] {
            let mut questions = Vec::new();
            let mut answers = vec![reply, "", "2"]
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let mut ask = |question: &str| {
                questions.push(question.to_owned());
                answers.pop()
            };
            let error = deploy(
                &api,
                &target(None, None),
                vec![7],
                "up-4",
                QUICK,
                Some(&mut ask),
            )
            .await
            .unwrap_err()
            .detail;
            assert!(error.contains("my-app was not made"), "{error}");
            assert!(questions[0].contains("blog") && questions[0].contains("shop"));
            assert!(questions[1].contains("[my-app]"));
            assert!(questions[2].contains("my-app") && questions[2].contains("shop"));
            assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());
        }
    }

    #[test]
    fn a_folder_name_becomes_a_service_name_the_web_interface_accepts() {
        let dir = tempfile::tempdir().unwrap();
        for (folder, expected) in [
            ("My App_v2", "my-app-v2"),
            ("2fast", "fast"),
            ("---", "app"),
            ("site-", "site"),
        ] {
            let path = dir.path().join(folder);
            std::fs::create_dir(&path).unwrap();
            let name = folder_name(&path);
            assert_eq!(name, expected, "{folder}");
        }
    }
}
