//! From a request to a plan: the writes, what they change, who owns those fields now, which
//! workloads it affects, and what to know first.
//!
//! # How each change is written
//!
//! - **An existing object** gets one JSON Patch. Its first operation tests
//!   `metadata.resourceVersion`, and every value it replaces or removes is tested first, so the
//!   patch applies whole or not at all. A restart sets the `kubectl.kubernetes.io/restartedAt`
//!   template annotation, as `kubectl rollout restart` does.
//! - **A new object** is created whole with `POST`.
//! - Both are sent with `fieldManager=zeabur` after a dry run with `fieldValidation=Strict`.
//! - **A deletion** is a `DELETE` with background propagation and preconditions on `uid` and
//!   `resourceVersion` (the `delete` module).
//! - **Objects Helm, Argo CD or Flux manage** may be restarted but not edited or deleted. A field
//!   one of them owns is never changed ([`crate::fields::reapplying_tool`]).

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine as _;
use k8s_openapi::api::apps::v1::ReplicaSet;
use k8s_openapi::api::core::v1::EnvVar;
use k8s_openapi::api::networking::v1::{Ingress, IngressTLS};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde_json::{Value, json};
use zeabur_graph::{Snapshot, Workload, workloads};
use zeabur_model::adapters::error_pages::maintenance_of;
use zeabur_model::adapters::gateway::Attachable;
use zeabur_model::adapters::provenance::{Tool, detect_tool};
use zeabur_model::kernel::names::Conventions;
use zeabur_model::{
    GATEWAY_GROUP, HttpRouteExt, Message, ParentKey, Project, SourceKind, WorkloadKind,
    WorkloadRef, http_route as httproutes,
};

use crate::access::redirect_rule;
use crate::certificates::{
    CLUSTER_ISSUER, CheckedCertificate, ISSUER, IssuerRead, issued_secret_name, tls_of,
};
use crate::change::{
    AddDomainChange, CertificateSource, Change, DataEdit, DataKind, FieldOwners, Fill,
    GatewayParent, HttpOnlyReason, ObjectName, Plan, PlanClass, PlanRequest, PlannedObject,
    RouteKind, RouteRef, Target, Warning, Write,
};
use crate::checks::ResourceRef;
use crate::create::ServedKind;
use crate::edit::edit_operations;
use crate::error_pages::shows_maintenance;
use crate::fields::{Step, owners, reapplier, reapplying_tool};
use crate::json::{add, apply_patch, meta_of, pointer, read_at, remove, replace, test};
use crate::releases::Release;
use crate::route_backend::{Feature, NewHost, NewRoute, RouteBackend, backend, unsupported};
use crate::rules::{
    EnvEdit, diff, env_entry, managed_code, route_name, tool_name, validate_env, validate_hostname,
};

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
type WorkingObject = Value;

/// The annotation `kubectl rollout restart` sets on the pod template.
pub const RESTARTED_AT: &str = "kubectl.kubernetes.io/restartedAt";

/// What a plan is computed from.
#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    /// The project's objects, as read with the person's credential.
    pub snapshot: &'a Snapshot,
    /// The project's `HTTPRoute` objects. A plan that could change what a route that does not
    /// read ([`httproutes::HttpRoute::spec_reads`]) does stops, naming it: a hostname, or a
    /// Service it sends to, is unknown.
    pub http_routes: &'a [httproutes::HttpRoute],
    /// The time the plan is made, RFC 3339; the restart annotation's value.
    pub now: &'a str,
    /// What the API read or checked for the request's changes.
    pub reads: Reads<'a>,
    /// What the API knows of the cluster.
    pub cluster: ClusterFacts<'a>,
    /// Zeabur's settings a plan writes into objects.
    pub settings: PlanSettings<'a>,
}

/// What the API read or checked for the request's changes.
#[derive(Debug, Clone, Copy)]
pub struct Reads<'a> {
    /// The objects the request edits as YAML or deletes, as read.
    pub objects: &'a [Fetched],
    /// The values of the Secrets the request edits as YAML, by name, where the person could read
    /// them.
    pub secret_values: &'a BTreeMap<String, BTreeMap<String, Vec<u8>>>,
    /// The releases of the workloads the request rolls back.
    pub releases: &'a BTreeMap<WorkloadRef, Vec<Release>>,
    /// The project's ReplicaSets, when the request deletes a workload: what a Deployment owns
    /// besides its pods, and which workload holds each pod.
    pub replica_sets: &'a [ReplicaSet],
    /// The reclaim policy of each PersistentVolume the person could read, by volume name, for
    /// the claims the request deletes.
    pub reclaim_policies: &'a BTreeMap<String, String>,
    /// The project's Namespace, as read, with `managedFields`: needed to adopt it, let it go
    /// or change its details; `None` when the request does none of these.
    pub namespace: Option<&'a WorkingObject>,
    /// What deleting the project reads besides its objects; `None` when the request does not
    /// delete it.
    pub deletion: Option<&'a crate::project_deletion::DeletionInput>,
    /// The `ClusterIssuers` the request names or a wildcard hostname would use, by name, as
    /// read (see the `certificates` module).
    pub issuers: &'a BTreeMap<String, IssuerRead>,
    /// The person's own certificates the request sets, checked, by hostname.
    pub certificates: &'a BTreeMap<String, CheckedCertificate>,
    /// The checked `known_hosts` lines of each host a deploy key of the request is for, by host
    /// as [`crate::deploy_key_host`] names it.
    pub known_hosts: &'a BTreeMap<String, String>,
    /// What Zeabur made for the project's databases, when the request deletes an object other
    /// than a workload with what was made for it.
    pub made: Option<&'a crate::made::MadeReads>,
}

impl Default for Reads<'_> {
    /// Nothing read.
    fn default() -> Self {
        static NO_SECRET_VALUES: BTreeMap<String, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
        static NO_RELEASES: BTreeMap<WorkloadRef, Vec<Release>> = BTreeMap::new();
        static NO_RECLAIM_POLICIES: BTreeMap<String, String> = BTreeMap::new();
        static NO_ISSUERS: BTreeMap<String, IssuerRead> = BTreeMap::new();
        static NO_CERTIFICATES: BTreeMap<String, CheckedCertificate> = BTreeMap::new();
        static NO_KNOWN_HOSTS: BTreeMap<String, String> = BTreeMap::new();
        Self {
            objects: &[],
            secret_values: &NO_SECRET_VALUES,
            releases: &NO_RELEASES,
            replica_sets: &[],
            reclaim_policies: &NO_RECLAIM_POLICIES,
            namespace: None,
            deletion: None,
            issuers: &NO_ISSUERS,
            certificates: &NO_CERTIFICATES,
            known_hosts: &NO_KNOWN_HOSTS,
            made: None,
        }
    }
}

/// What the API knows of the cluster.
#[derive(Debug, Clone, Copy)]
pub struct ClusterFacts<'a> {
    /// The Gateways with listeners that accept an `HTTPRoute` from the project's namespace;
    /// `None` when they could not be read.
    pub gateways: Option<&'a [Attachable]>,
    /// The cluster's `StorageClasses`; `None` when they could not be listed.
    pub storage_classes: Option<&'a [StorageClassInfo]>,
    /// Whether Stakater Reloader runs in the cluster; `None` when that could not be read.
    pub reloader: Option<bool>,
    /// The kinds the cluster serves, from discovery: what a `create` may make. Empty: discovery
    /// was not read, and every `create` is refused.
    pub kinds: &'a [ServedKind],
    /// Some namespace carries [`zeabur_model::kernel::isolation::PLATFORM_LABEL`]: a new project
    /// gets its `NetworkPolicy`.
    pub platform_namespaces: bool,
    /// The largest allocatable memory and CPU of one node, which a build limit may not pass;
    /// `None` when the nodes could not be read.
    pub node_capacity: Option<NodeCapacity>,
}

impl Default for ClusterFacts<'_> {
    /// No Gateways or `StorageClasses`, no served kinds, and nothing else known.
    fn default() -> Self {
        Self {
            gateways: Some(&[]),
            storage_classes: Some(&[]),
            reloader: None,
            kinds: &[],
            platform_namespaces: false,
            node_capacity: None,
        }
    }
}

/// Zeabur's settings a plan writes into objects.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlanSettings<'a> {
    /// The `ClusterIssuer` the chart names for new hostnames (`domains.clusterIssuer`); `None`:
    /// a new hostname gets HTTPS only where its Ingress already asks cert-manager for it.
    pub cluster_issuer: Option<&'a str>,
    /// The registry Zeabur Builder pushes to and nodes pull from (`builds.registry`); `None`:
    /// services are not built in this cluster.
    pub build_registry: Option<&'a str>,
    /// The URL people open Zeabur at (`--public-url`), without a trailing slash; `None`: a
    /// `Build` Zeabur writes gets no link to its service's Builds tab.
    pub public_url: Option<&'a str>,
}

/// The most one node can give a pod.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeCapacity {
    /// The largest allocatable memory of a node, in bytes.
    pub memory_bytes: u64,
    /// The largest allocatable CPU of a node, in millicores.
    pub cpu_millicores: u64,
}

impl<'a> Input<'a> {
    /// An input of `snapshot` at `now` and nothing else. The rest is set with struct update
    /// syntax.
    #[must_use]
    pub fn new(snapshot: &'a Snapshot, now: &'a str) -> Self {
        Self {
            snapshot,
            http_routes: &[],
            now,
            reads: Reads::default(),
            cluster: ClusterFacts::default(),
            settings: PlanSettings::default(),
        }
    }
}

/// What a plan needs to know of a `StorageClass`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageClassInfo {
    /// Its name.
    pub name: String,
    /// `allowVolumeExpansion`: its claims may grow [k8s-expand].
    ///
    /// [k8s-expand]: https://kubernetes.io/docs/concepts/storage/persistent-volumes/#expanding-persistent-volumes-claims
    pub allow_expansion: bool,
    /// It is the cluster's default (`storageclass.kubernetes.io/is-default-class`).
    pub default: bool,
}

/// An object read for a YAML edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    /// Its resource.
    pub resource: ResourceRef,
    /// Its name.
    pub name: String,
    /// The object, with `managedFields`.
    pub object: WorkingObject,
}

/// Why a plan cannot be made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code}: {detail}")]
pub struct PlanError {
    /// A stable `snake_case` code.
    pub code: String,
    /// What kind of failure it is.
    pub kind: ErrorKind,
    /// What happened, for a person.
    pub detail: String,
    /// The tool that manages the object or owns the field, when that is why it was refused.
    pub managed_by: Option<Tool>,
    /// The index of the change it concerns in the request.
    pub change: Option<usize>,
    /// The line of that change's YAML it concerns, from 1.
    pub line: Option<u64>,
    /// The field it concerns, as kube-apiserver writes it (`metadata.namespace`).
    pub field: Option<String>,
    /// What happened and what to do, as sentences a client words; `None`: the problem kind's own.
    pub words: Option<Box<Words>>,
}

/// A [`PlanError`] as sentences a client words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Words {
    /// What happened.
    pub summary: Message,
    /// What to do.
    pub fix: Message,
}

/// The kinds of [`PlanError`], which map onto problem kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The request is malformed.
    BadRequest,
    /// Something it names does not exist.
    NotFound,
    /// It conflicts with who manages the object or what is already there.
    Conflict,
    /// It asks for something the object cannot take.
    Invalid,
    /// It would adopt a namespace Kubernetes keeps for itself.
    SystemNamespace,
    /// Zeabur could not read what it needs from the cluster.
    Unavailable,
}

pub(crate) fn error(kind: ErrorKind, code: &str, detail: impl Into<String>) -> PlanError {
    PlanError {
        code: code.to_owned(),
        kind,
        detail: detail.into(),
        managed_by: None,
        change: None,
        line: None,
        field: None,
        words: None,
    }
}

/// One object being changed.
///
/// Edge: `original`, `current` and `operations` stay `serde_json::Value`. The plan carries any
/// object, edits `current` with JSON Patch and shows the patch; a read of a known kind goes
/// through `crate::json::read_at` and `meta_of`.
#[expect(
    clippy::disallowed_types,
    reason = "`original`, `current` and `operations` stay `serde_json::Value`"
)]
pub(crate) struct Working {
    pub(crate) target: Target,
    /// The object as read, with `managedFields`; `None` for a creation.
    pub(crate) original: Option<Value>,
    /// The object after the edits so far.
    pub(crate) current: Value,
    pub(crate) operations: Vec<Value>,
    pub(crate) owners: Vec<FieldOwners>,
    /// The write deletes the object.
    pub(crate) deleted: bool,
    /// The deletion propagates in the foreground ([`Write::Delete`]).
    pub(crate) foreground: bool,
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) struct Planner<'a> {
    pub(crate) input: Input<'a>,
    pub(crate) conventions: &'a Conventions,
    pub(crate) project: Project,
    pub(crate) objects: Vec<Working>,
    pub(crate) restarts: BTreeSet<WorkloadRef>,
    pub(crate) impact: BTreeSet<WorkloadRef>,
    pub(crate) warnings: Vec<Warning>,
    /// The objects `create` changes make, with the index of their change.
    pub(crate) created: Vec<(Target, usize)>,
    /// The objects the request's `create` changes give, read before any change is planned.
    pub(crate) requested: Vec<Value>,
    /// The merge patch of a Secret a copy writes, by object index: the `stringData` keys the apply
    /// fills in, and the labels and annotations it sets.
    pub(crate) merges: BTreeMap<usize, Merge>,
    /// The key changes of a Secret, by object index.
    pub(crate) keys: BTreeMap<usize, KeyChanges>,
    /// The Secret values the apply fills in, by object index.
    pub(crate) fills: BTreeMap<usize, Fill>,
}

/// The merge patch of a Secret a copy writes.
#[derive(Debug)]
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) struct Merge {
    /// `stringData` keys the apply fills in.
    pub(crate) string_data: serde_json::Map<String, Value>,
    /// Labels set.
    pub(crate) labels: serde_json::Map<String, Value>,
    /// Annotations set.
    pub(crate) annotations: serde_json::Map<String, Value>,
}

/// The key changes of a Secret, sent as JSON Patch operations after the plan's precondition.
///
/// kube-apiserver merges `stringData` into `data` and never returns `stringData`
/// [k8s-secret]. The plan does not compute that result: it takes the Secret after the change
/// from the answer to a dry run of the write.
///
/// [k8s-secret]: https://kubernetes.io/docs/reference/kubernetes-api/config-and-storage-resources/secret-v1/
#[derive(Debug, Default)]
pub(crate) struct KeyChanges {
    /// The keys set, with their values as the person entered them.
    set: BTreeMap<String, String>,
    /// The keys removed.
    removed: BTreeSet<String>,
    /// The labels and annotations removed, as JSON pointers.
    unmarked: BTreeSet<String>,
}

impl KeyChanges {
    pub(crate) fn set(&mut self, key: &str, value: &str) {
        self.removed.remove(key);
        self.set.insert(key.to_owned(), value.to_owned());
    }

    pub(crate) fn remove(&mut self, key: &str) {
        self.set.remove(key);
        self.removed.insert(key.to_owned());
    }

    pub(crate) fn unmark(&mut self, path: &[&str]) {
        self.unmarked.insert(pointer(path));
    }

    /// The operations. An `add` needs its parent to exist [rfc6902-add], and a stored Secret has
    /// no `stringData`, so the keys set go as one `add` of the whole `/stringData`.
    ///
    /// [rfc6902-add]: https://www.rfc-editor.org/rfc/rfc6902#section-4.1
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn operations(self) -> Vec<Value> {
        let mut operations = Vec::new();
        if !self.set.is_empty() {
            operations.push(add("/stringData", json!(self.set)));
        }
        operations.extend(self.removed.iter().map(|k| remove(&pointer(&["data", k]))));
        operations.extend(self.unmarked.iter().map(|p| remove(p)));
        operations
    }
}

impl Merge {
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn body(self) -> Value {
        #[expect(
            clippy::disallowed_types,
            reason = "a plan's working object is a Value edited by JSON Patch"
        )]
        fn put(
            into: &mut serde_json::Map<String, Value>,
            field: &str,
            map: serde_json::Map<String, Value>,
        ) {
            if !map.is_empty() {
                into.insert(field.to_owned(), Value::Object(map));
            }
        }
        let mut body = serde_json::Map::new();
        let mut metadata = serde_json::Map::new();
        put(&mut body, "stringData", self.string_data);
        put(&mut metadata, "labels", self.labels);
        put(&mut metadata, "annotations", self.annotations);
        put(&mut body, "metadata", metadata);
        Value::Object(body)
    }
}

/// The plan for `request` against `input`.
///
/// # Errors
///
/// When a change names something that does not exist, edits an object Helm, Argo CD or Flux
/// manages, touches a field one of them owns, or is not valid.
#[expect(
    clippy::large_types_passed_by_value,
    reason = "an Input is borrowed reads, moved once into the planner"
)]
pub fn plan(input: Input<'_>, request: &PlanRequest) -> Result<Plan, PlanError> {
    plan_with(input, request, &Conventions::ZEABUR)
}

/// The class of `changes`, which all share it; [`PlanClass::Objects`] when there are none.
///
/// # Errors
///
/// When a change that is planned alone comes with others, or a namespace change comes with
/// changes to objects.
pub fn class_of(changes: &[Change]) -> Result<PlanClass, PlanError> {
    let Some(first) = changes.first().map(Change::class) else {
        return Ok(PlanClass::Objects);
    };
    if changes.len() == 1 {
        return Ok(first);
    }
    if let Some(alone) = changes.iter().map(Change::class).find(|c| c.alone()) {
        return Err(alone_problem(alone));
    }
    if changes.iter().all(|c| c.class() == first) {
        Ok(first)
    } else {
        Err(alone_problem(PlanClass::Namespace))
    }
}

/// The problem of a change of `class` that comes with changes of another class.
fn alone_problem(class: PlanClass) -> PlanError {
    let (code, detail) = match class {
        PlanClass::Objects | PlanClass::Namespace => (
            "namespace_change_alone",
            "Adopting a namespace, letting it go and a project's details are planned apart from \
             changes to the objects in it.",
        ),
        PlanClass::CreateProject => (
            "create_project_alone",
            "A new project is planned on its own; add what goes in it once it exists.",
        ),
        PlanClass::DeleteProject | PlanClass::ForceDeleteProject => (
            "delete_project_alone",
            "Deleting a project is planned on its own.",
        ),
        PlanClass::DebugContainer | PlanClass::ClusterTools => {
            (TERMINAL_ALONE, TERMINAL_ALONE_DETAIL)
        }
    };
    error(ErrorKind::BadRequest, code, detail)
}

const TERMINAL_ALONE: &str = "terminal_change_alone";
const TERMINAL_ALONE_DETAIL: &str = "A debug container and a tools pod are planned on their own, \
                                     from what the pod or the person's session says.";

/// [`plan`] under the labels, annotations and field manager of `conventions`.
///
/// # Errors
///
/// As [`plan`].
#[expect(
    clippy::large_types_passed_by_value,
    reason = "an Input is borrowed reads, moved once into the planner"
)]
pub fn plan_with(
    input: Input<'_>,
    request: &PlanRequest,
    conventions: &Conventions,
) -> Result<Plan, PlanError> {
    if request.changes.is_empty() {
        return Err(error(
            ErrorKind::BadRequest,
            "no_changes",
            "The plan has no changes.",
        ));
    }
    class_of(&request.changes)?;
    let mut planner = Planner {
        input,
        conventions,
        project: zeabur_graph::project_with(input.snapshot, conventions),
        objects: Vec::new(),
        restarts: BTreeSet::new(),
        impact: BTreeSet::new(),
        warnings: Vec::new(),
        created: Vec::new(),
        requested: request
            .changes
            .iter()
            .filter_map(crate::create::created_object)
            .filter_map(Result::ok)
            .collect(),
        merges: BTreeMap::new(),
        keys: BTreeMap::new(),
        fills: BTreeMap::new(),
    };
    for index in crate::create::order(&request.changes) {
        let Some(change) = request.changes.get(index) else {
            continue;
        };
        planner.change(change, index).map_err(|e| PlanError {
            change: Some(index),
            ..e
        })?;
    }
    planner.finish()
}

impl<'a> Planner<'a> {
    #[expect(clippy::too_many_lines, reason = "one arm per change kind")]
    fn change(&mut self, change: &Change, index: usize) -> Result<(), PlanError> {
        match change {
            Change::Env {
                workload,
                container,
                changes,
            } => self.env(workload, container.as_deref(), changes),
            Change::Data {
                kind,
                name,
                changes,
            } => self.data(*kind, name, changes),
            Change::AddDomain(add) => self.add_domain(add),
            Change::Certificate(change) => {
                self.certificate(&change.route, &change.hostname, &change.certificate)
            }
            Change::RenameDomain { route, from, to } => self.rename_domain(route, from, to),
            Change::RemoveDomain { route, hostname } => self.remove_domain(route, hostname),
            Change::Redirect(redirect) => self.redirect(
                &redirect.route,
                &redirect.hostname,
                redirect.to.as_deref(),
                redirect.permanent,
            ),
            Change::BasicAuth(auth) => self.basic_auth(&auth.route, auth.user.as_ref()),
            Change::IpAllow(allow) => self.ip_allow(&allow.route, allow.enabled, &allow.cidrs),
            Change::EgressLimit(limit) => self.egress_limit(limit),
            Change::ErrorPageHtml(pages) => self.error_page_html(pages),
            Change::ErrorPages(pages) => self.error_pages(&pages.route, pages.enabled),
            Change::Maintenance(change) => {
                self.maintenance(&change.route, &change.hostname, change.enabled)
            }
            Change::EnvImport(import) => self.env_import(import),
            Change::PublicPort(public) => self.public_port(public),
            Change::Create { .. } => self.create(change, index),
            Change::CopyS3Keys(copy) => self.copy_s3_keys(copy, index),
            Change::CreateBuiltService(service) => self.create_built_service(service, index),
            Change::SetBuild(change) => self.set_build(change, index),
            Change::RemoveBuild { workload } => self.remove_build(workload),
            Change::CreateImageService(service) => self.create_image_service(service, index),
            Change::Restart { workload } => self.restart_workload(workload),
            Change::RestartRoot { resource, name } => self.restart_root(resource, name),
            Change::Rollback { workload, revision } => self.rollback(workload, *revision),
            Change::ExpandVolume { claim, size } => self.expand_volume(claim, size),
            Change::LabelVolume(change) => {
                self.label_volume(&change.claim, &change.labels, &change.annotations)
            }
            Change::AddVolume {
                workload,
                container,
                volume,
            } => self.add_volume(workload, container.as_deref(), volume),
            Change::EditMount {
                workload,
                container,
                mount_path,
                new_mount_path,
                read_only,
            } => self.edit_mount(
                workload,
                container.as_deref(),
                mount_path,
                new_mount_path.as_deref(),
                *read_only,
            ),
            Change::RemoveVolume {
                workload,
                container,
                mount_path,
            } => self.remove_volume(workload, container.as_deref(), mount_path),
            Change::SwapClaim { workload, from, to } => self.swap_claim(workload, from, to),
            Change::Probe {
                workload,
                container,
                probe,
                set,
            } => self.probe(workload, container.as_deref(), *probe, set.as_ref()),
            Change::Port {
                workload,
                container,
                from,
                to,
            } => self.port(workload, container.as_deref(), *from, *to),
            Change::Image {
                workload,
                container,
                image,
            } => self.image(workload, container.as_deref(), image),
            Change::Rebuild { build } => self.rebuild(build),
            Change::UploadToken { build, request } => self.upload_token(build, request),
            Change::ArchiveDigest { build, digest } => self.archive_digest(build, digest),
            Change::BuildOptions(change) => self.build_options(change),
            Change::AutoUpdate { workload, update } => self.auto_update(workload, update),
            Change::Group { workload, group } => self.group(workload, group.as_deref()),
            Change::Scale { workload, replicas } => self.scale(workload, *replicas),
            Change::ConfigReload { workload, enabled } => self.config_reload(workload, *enabled),
            Change::SecurityProfile { workload, profile } => {
                self.security_profile(workload, *profile)
            }
            Change::Resources {
                workload,
                container,
                requests,
                limits,
            } => self.resources(workload, container.as_deref(), requests, limits),
            Change::Edit {
                resource,
                name,
                yaml,
                spec_only,
            } => self.edit(resource, name, yaml, *spec_only),
            Change::Delete {
                resource,
                name,
                resource_version,
                owned,
                with,
            } => self.delete_change(
                resource,
                name,
                resource_version.as_deref(),
                *owned,
                with.as_deref(),
            ),
            Change::CreateProject { display_name } => self.create_project(display_name.as_deref()),
            Change::Adopt => self.adopt(),
            Change::Unadopt => self.unadopt(),
            Change::DeleteProject => self.delete_project(),
            Change::ForceDeleteProject => self.force_delete_project(),
            Change::Details {
                display_name,
                description,
                icon,
            } => self.details(display_name.as_deref(), description.as_deref(), *icon),
            Change::BuildLimits {
                build_memory,
                build_cpu,
            } => self.build_limits(build_memory.as_deref(), build_cpu.as_deref()),
            Change::ScheduleTask {
                from,
                container,
                name,
                schedule,
                time_zone,
                command,
                concurrency,
                keep_succeeded,
                keep_failed,
            } => self.schedule_task(&crate::tasks::TaskRequest {
                from,
                container: container.as_deref(),
                name,
                schedule,
                time_zone: time_zone.as_deref(),
                command,
                concurrency: *concurrency,
                keep_succeeded: *keep_succeeded,
                keep_failed: *keep_failed,
            }),
            Change::RunTask { cron_job } => self.run_task(cron_job),
            Change::EditTask {
                cron_job,
                schedule,
                time_zone,
                command,
                concurrency,
                keep_succeeded,
                keep_failed,
                paused,
            } => self.edit_task(&crate::tasks::TaskEdit {
                cron_job,
                schedule: schedule.as_deref(),
                time_zone: time_zone.as_deref(),
                command: command.as_deref(),
                concurrency: *concurrency,
                keep_succeeded: *keep_succeeded,
                keep_failed: *keep_failed,
                paused: *paused,
            }),
            Change::PageServer(_) | Change::Template(_) => Err(error(
                ErrorKind::BadRequest,
                "unopened_template",
                "A template is planned by the server that carries it.",
            )),
            Change::DebugContainer { .. } | Change::ClusterTools => Err(error(
                ErrorKind::BadRequest,
                TERMINAL_ALONE,
                TERMINAL_ALONE_DETAIL,
            )),
        }
    }

    fn restart_workload(&mut self, workload: &WorkloadRef) -> Result<(), PlanError> {
        let found = self.workload(workload)?;
        if matches!(found.kind(), WorkloadKind::Job | WorkloadKind::CronJob) {
            return Err(error(
                ErrorKind::Invalid,
                "not_restartable",
                format!(
                    "{} {} runs to completion; it has no pods to replace.",
                    workload.kind.as_str(),
                    workload.name
                ),
            ));
        }
        self.restarts.insert(workload.clone());
        self.impact.insert(workload.clone());
        Ok(())
    }

    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn restart_root(&mut self, resource: &ResourceRef, name: &str) -> Result<(), PlanError> {
        let object = self
            .input
            .reads
            .objects
            .iter()
            .find(|f| &f.resource == resource && f.name == name)
            .map(|f| f.object.clone())
            .ok_or_else(|| {
                error(
                    ErrorKind::NotFound,
                    "unknown_object",
                    format!("There is no {} named {name}.", resource.resource),
                )
            })?;
        let kind = object
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let target = Target {
            api_version: resource.api_version(),
            kind,
            plural: resource.resource.clone(),
            name: name.to_owned(),
        };
        let index = self.working(target, object);
        let operations = restarted_at(&self.current(index), &["metadata"], self.input.now);
        self.patch(index, operations)
    }

    // ── Lookups ──────────────────────────────────────────────────────────────────────────────

    pub(crate) fn workload(&self, reference: &WorkloadRef) -> Result<Workload<'a>, PlanError> {
        workloads(self.input.snapshot)
            .into_iter()
            .find(|w| w.kind() == reference.kind && w.name() == reference.name)
            .ok_or_else(|| {
                error(
                    ErrorKind::NotFound,
                    "unknown_workload",
                    format!(
                        "There is no {} named {}.",
                        reference.kind.as_str(),
                        reference.name
                    ),
                )
            })
    }

    /// The working copy of an object, read once.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn working(&mut self, target: Target, object: Value) -> usize {
        if let Some(index) = self.objects.iter().position(|w| w.target == target) {
            return index;
        }
        self.objects.push(Working {
            target,
            current: object.clone(),
            original: Some(object),
            operations: Vec::new(),
            owners: Vec::new(),
            deleted: false,
            foreground: false,
        });
        self.objects.len() - 1
    }

    /// Records who owns `path` in object `index`, refusing when Helm, Argo CD or Flux does.
    pub(crate) fn claim(
        &mut self,
        index: usize,
        path: &[Step],
        shown: &str,
    ) -> Result<(), PlanError> {
        let Some(working) = self.objects.get_mut(index) else {
            return Ok(());
        };
        let managers = working
            .original
            .as_ref()
            .map_or_else(Vec::new, |o| owners(o, path));
        if let Some((manager, tool)) = managers
            .iter()
            .find_map(|m| reapplying_tool(m).map(|tool| (m, tool)))
        {
            return Err(PlanError {
                managed_by: Some(tool),
                ..error(
                    ErrorKind::Conflict,
                    "field_managed_by_tool",
                    format!(
                        "{shown} of {} {} is managed by {manager}, which would restore it; change it there instead.",
                        working.target.kind, working.target.name
                    ),
                )
            });
        }
        if !managers.is_empty() {
            let mut reappliers: Vec<_> = managers.iter().filter_map(|m| reapplier(m)).collect();
            reappliers.sort();
            reappliers.dedup();
            working.owners.push(FieldOwners {
                path: shown.to_owned(),
                managers,
                reappliers,
            });
        }
        Ok(())
    }

    /// Object `index` after the edits so far.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn current(&self, index: usize) -> Value {
        self.objects
            .get(index)
            .map_or(Value::Null, |w| w.current.clone())
    }

    /// Applies `operations` to object `index` now, so later edits see their effect.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn patch(&mut self, index: usize, operations: Vec<Value>) -> Result<(), PlanError> {
        let Some(working) = self.objects.get_mut(index) else {
            return Ok(());
        };
        working.current = apply_patch(&working.current, &operations)
            .map_err(|e| error(ErrorKind::Invalid, "patch_does_not_apply", e.to_string()))?;
        working.operations.extend(operations);
        Ok(())
    }

    pub(crate) fn refuse_managed(
        meta: &ObjectMeta,
        kind: &str,
        name: &str,
    ) -> Result<(), PlanError> {
        detect_tool(meta).map_or(Ok(()), |tool| {
            let place = match tool {
                Tool::Helm => "the release's values",
                Tool::ArgoCd | Tool::Flux => "its Git repository",
            };
            Err(PlanError {
                managed_by: Some(tool),
                ..error(
                    ErrorKind::Conflict,
                    managed_code(tool),
                    format!(
                        "{kind} {name} is managed by {}, which would undo this edit on its next \
                         sync; change it in {place} instead.",
                        tool_name(tool),
                    ),
                )
            })
        })
    }

    // ── Environment ──────────────────────────────────────────────────────────────────────────

    pub(crate) fn env(
        &mut self,
        reference: &WorkloadRef,
        container: Option<&str>,
        edits: &[EnvEdit],
    ) -> Result<(), PlanError> {
        validate_env(edits)
            .map_err(|r| error(ErrorKind::BadRequest, &r.0, "The variables are not valid."))?;
        let found = self.workload(reference)?;
        Self::refuse_managed(found.meta(), reference.kind.as_str(), &reference.name)?;
        let (name, position) = container_at(found, reference, container)?;
        let object = workload_json(found)?;
        let index = self.working(workload_target(found), object);
        self.impact.insert(reference.clone());
        let mut base: Vec<&str> = reference.kind.pod_template_path().to_vec();
        base.extend(["spec", "containers"]);
        let position_text = position.to_string();
        let mut container_path = base.clone();
        container_path.push(&position_text);
        let container_pointer = pointer(&container_path);
        let mut steps = pod_spec_steps(reference.kind);
        steps.extend([Step::field("containers"), Step::named(&name)]);
        for edit in edits {
            let mut path = steps.clone();
            path.extend([Step::field("env"), Step::named(&edit.name)]);
            let shown = format!("env {} of container {name}", edit.name);
            let current_env = self.objects.get(index).and_then(|w| {
                read_at::<Vec<EnvVar>>(&w.current, &format!("{container_pointer}/env"))
            });
            let existing = current_env
                .as_ref()
                .and_then(|env| env.iter().position(|e| e.name == edit.name));
            match (edit.op.as_str(), existing) {
                ("set", Some(at)) => {
                    self.claim(index, &path, &shown)?;
                    let entry = format!("{container_pointer}/env/{at}");
                    self.patch(
                        index,
                        vec![
                            test(&format!("{entry}/name"), json!(edit.name)),
                            replace(&entry, env_entry(edit)),
                        ],
                    )?;
                }
                ("set", None) => {
                    let operation = if current_env.is_some() {
                        add(&format!("{container_pointer}/env/-"), env_entry(edit))
                    } else {
                        add(
                            &format!("{container_pointer}/env"),
                            json!([env_entry(edit)]),
                        )
                    };
                    self.patch(index, vec![operation])?;
                }
                (_, Some(at)) => {
                    self.claim(index, &path, &shown)?;
                    let entry = format!("{container_pointer}/env/{at}");
                    self.patch(
                        index,
                        vec![
                            test(&format!("{entry}/name"), json!(edit.name)),
                            remove(&entry),
                        ],
                    )?;
                }
                (_, None) => {
                    return Err(error(
                        ErrorKind::NotFound,
                        "unknown_env_var",
                        format!("Container {name} has no variable {}.", edit.name),
                    ));
                }
            }
        }
        Ok(())
    }

    // ── ConfigMap and Secret keys ────────────────────────────────────────────────────────────

    /// Puts the values of Secret `name` the person read into `object`'s `data`, encoded.
    ///
    /// # Errors
    ///
    /// When they were not read: the edit would be compared with an object without its keys.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn with_secret_values(
        &self,
        name: &str,
        object: &mut Value,
    ) -> Result<(), PlanError> {
        let Some(values) = self.input.reads.secret_values.get(name) else {
            return Err(error(
                ErrorKind::BadRequest,
                "secret_not_read",
                format!("Secret {name} was not read, so it cannot be changed."),
            ));
        };
        let data: serde_json::Map<String, Value> = values
            .iter()
            .map(|(key, bytes)| {
                (
                    key.clone(),
                    json!(base64::engine::general_purpose::STANDARD.encode(bytes)),
                )
            })
            .collect();
        if !data.is_empty()
            && let Some(map) = object.as_object_mut()
        {
            map.insert("data".to_owned(), Value::Object(data));
        }
        Ok(())
    }

    /// Plans `edits` to the keys of ConfigMap or Secret `name`. A set value is plain text.
    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn data(
        &mut self,
        kind: DataKind,
        name: &str,
        edits: &[DataEdit],
    ) -> Result<(), PlanError> {
        if edits.is_empty() {
            return Err(error(
                ErrorKind::BadRequest,
                "no_changes",
                "No keys to change.",
            ));
        }
        let (kind_name, plural) = match kind {
            DataKind::ConfigMap => ("ConfigMap", "configmaps"),
            DataKind::Secret => ("Secret", "secrets"),
        };
        let found = match kind {
            DataKind::ConfigMap => self
                .input
                .snapshot
                .config_map(name)
                .map(|o| (o.metadata.clone(), to_json(o))),
            DataKind::Secret => self
                .input
                .snapshot
                .secret(name)
                .map(|o| (o.metadata.clone(), to_json(o))),
        };
        let Some((meta, json_object)) = found else {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_object",
                format!("There is no {kind_name} named {name}."),
            ));
        };
        Self::refuse_managed(&meta, kind_name, name)?;
        let json_object = json_object?;
        let target = Target {
            api_version: "v1".to_owned(),
            kind: kind_name.to_owned(),
            plural: plural.to_owned(),
            name: name.to_owned(),
        };
        let index = self.working(target, json_object);
        let current = self.current(index);
        for edit in edits {
            if edit.key.is_empty()
                || !edit
                    .key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            {
                return Err(error(
                    ErrorKind::BadRequest,
                    "invalid_key",
                    format!("{:?} is not a valid key.", edit.key),
                ));
            }
            if !matches!(edit.op.as_str(), "set" | "remove") {
                return Err(error(
                    ErrorKind::BadRequest,
                    "invalid_data_op",
                    "A key change is set or remove.",
                ));
            }
            if current
                .pointer(&pointer(&["binaryData", &edit.key]))
                .is_some()
            {
                return Err(error(
                    ErrorKind::Invalid,
                    "key_in_binary_data",
                    format!("{} holds binary data; edit it as YAML.", edit.key),
                ));
            }
        }
        match kind {
            DataKind::ConfigMap => self.config_map_keys(index, name, &current, edits)?,
            DataKind::Secret => self.secret_keys(index, name, edits)?,
        }
        self.readers(kind, name);
        Ok(())
    }

    /// A ConfigMap's key changes: the object as read with the keys changed, compared as a YAML
    /// edit is.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn config_map_keys(
        &mut self,
        index: usize,
        name: &str,
        current: &Value,
        edits: &[DataEdit],
    ) -> Result<(), PlanError> {
        let mut edited = current.clone();
        let mut data = edited
            .get("data")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for edit in edits {
            if edit.op == "set" {
                let value = edit.value.as_deref().unwrap_or_default();
                data.insert(edit.key.clone(), json!(value));
            } else if data.remove(&edit.key).is_none() {
                return Err(error(
                    ErrorKind::NotFound,
                    "unknown_key",
                    format!("{name} has no key {}.", edit.key),
                ));
            }
        }
        if let Some(object) = edited.as_object_mut() {
            object.insert("data".to_owned(), Value::Object(data));
        }
        for operation in edit_operations(current, &edited) {
            self.claim(index, &operation.field, &operation.shown)?;
            self.patch(index, operation.operations)?;
        }
        Ok(())
    }

    /// A Secret's key changes, as [`KeyChanges`]: the plan reads none of its values.
    fn secret_keys(
        &mut self,
        index: usize,
        name: &str,
        edits: &[DataEdit],
    ) -> Result<(), PlanError> {
        self.refuse_beside_copy(index, name)?;
        let keys: BTreeSet<&String> = edits.iter().map(|e| &e.key).collect();
        // The patch writes every key in it, so each one is checked.
        for key in &keys {
            self.claim(
                index,
                &[Step::field("data"), Step::field(key)],
                &format!("data.{key}"),
            )?;
        }
        self.detach_s3_keys(index, keys.into_iter())?;
        let changes = self.keys.entry(index).or_default();
        for edit in edits {
            if edit.op == "set" {
                changes.set(&edit.key, edit.value.as_deref().unwrap_or_default());
            } else {
                changes.remove(&edit.key);
            }
        }
        Ok(())
    }

    /// Notes the workloads that read ConfigMap or Secret `name`, and the restarts its new keys
    /// need.
    pub(crate) fn readers(&mut self, kind: DataKind, name: &str) {
        let kind_name = match kind {
            DataKind::ConfigMap => "ConfigMap",
            DataKind::Secret => "Secret",
        };
        let resource_kind = match kind {
            DataKind::ConfigMap => SourceKind::ConfigMap,
            DataKind::Secret => SourceKind::Secret,
        };
        let mut env_readers = BTreeSet::new();
        let mut reloaded = BTreeSet::new();
        for service in &self.project.services {
            let reference = WorkloadRef {
                kind: service.workload.kind,
                name: service.workload.name.clone(),
            };
            let reads_env = service.containers.iter().any(|c| {
                c.env.iter().any(|e| {
                    e.source.kind == resource_kind && e.source.name.as_deref() == Some(name)
                }) || c.imported_env.iter().any(|e| {
                    e.source.kind == resource_kind && e.source.name.as_deref() == Some(name)
                })
            });
            let mounts = service.containers.iter().any(|c| {
                c.mounts.iter().any(|m| {
                    m.object
                        .as_ref()
                        .is_some_and(|o| o.kind == kind_name && o.name == name)
                })
            });
            if reads_env || mounts {
                self.impact.insert(reference.clone());
            }
            if matches!(
                service.workload.kind,
                WorkloadKind::Job | WorkloadKind::CronJob
            ) {
                continue;
            }
            // Reloader replaces the pods of every workload that follows the object and refers to
            // it, by environment or by volume; one Zeabur saw is not running restarts nothing.
            let follows = self.input.cluster.reloader != Some(false)
                && service
                    .config_reload
                    .as_ref()
                    .is_some_and(|r| r.follows(kind == DataKind::Secret, name));
            if follows && (reads_env || mounts) {
                reloaded.insert(reference);
            } else if reads_env {
                env_readers.insert(reference);
            }
        }
        if !reloaded.is_empty() {
            self.warnings.push(Warning::ReloaderRestarts {
                workloads: reloaded.into_iter().collect(),
                confirmed: self.input.cluster.reloader == Some(true),
            });
        }
        if !env_readers.is_empty() {
            self.warnings.push(Warning::RestartNeeded {
                workloads: env_readers.into_iter().collect(),
            });
        }
    }

    // ── Domains ──────────────────────────────────────────────────────────────────────────────

    /// Stops a plan that needs what the `HTTPRoutes` that do not read would say: `what` it could
    /// not tell about them.
    ///
    /// # Errors
    ///
    /// When a route of the project does not read; the error names each.
    pub(crate) fn refuse_unreadable_routes(&self, what: &str) -> Result<(), PlanError> {
        let names: Vec<&str> = self
            .input
            .http_routes
            .iter()
            .filter(|r| !r.spec_reads())
            .map(HttpRouteExt::route_name)
            .collect();
        if names.is_empty() {
            return Ok(());
        }
        Err(error(
            ErrorKind::Invalid,
            "unreadable_route",
            format!(
                "HTTPRoute {} does not read, so Zeabur cannot tell {what}. Fix the route with kubectl first.",
                names.join(", ")
            ),
        ))
    }

    fn hostname_in_use(&self, hostname: &str) -> bool {
        let ingress = self.input.snapshot.ingresses.iter().any(|i| {
            i.spec
                .iter()
                .flat_map(|s| s.rules.iter().flatten())
                .any(|r| r.host.as_deref() == Some(hostname))
        });
        ingress
            || self
                .input
                .http_routes
                .iter()
                .any(|r| r.spec.hostnames.iter().flatten().any(|h| h == hostname))
    }

    /// The name "Add domain" gives the route of `hostname`, after the first workload behind
    /// `services` (else `fallback`), so deleting the service takes the route along. Refused when a
    /// route has it.
    pub(crate) fn own_route_name(
        &self,
        services: &BTreeSet<String>,
        fallback: &str,
        hostname: &str,
    ) -> Result<String, PlanError> {
        let workload = self.behind(services).into_iter().next();
        let name = route_name(
            workload.as_ref().map_or(fallback, |w| w.name.as_str()),
            hostname,
        );
        let taken =
            self.input
                .snapshot
                .ingresses
                .iter()
                .any(|i| i.metadata.name.as_deref() == Some(name.as_str()))
                || self
                    .input
                    .http_routes
                    .iter()
                    .any(|r| r.route_name() == name)
                || self.objects.iter().any(|w| {
                    w.target == ingress_target(&name) || w.target == http_route_target(&name)
                });
        if taken {
            return Err(error(
                ErrorKind::Conflict,
                "route_name_taken",
                format!("A route named {name} already exists."),
            ));
        }
        Ok(name)
    }

    /// The workloads behind Services `services`.
    pub(crate) fn behind(&self, services: &BTreeSet<String>) -> Vec<WorkloadRef> {
        self.project
            .services
            .iter()
            .filter(|s| s.endpoint_names.iter().any(|e| services.contains(e)))
            .map(|s| WorkloadRef {
                kind: s.workload.kind,
                name: s.workload.name.clone(),
            })
            .collect()
    }

    #[expect(clippy::too_many_lines, reason = "one change kind, read top to bottom")]
    fn add_domain(&mut self, change: &AddDomainChange) -> Result<(), PlanError> {
        let reference = &change.workload;
        let certificate = change.certificate.as_ref();
        let hostname = change.hostname.to_ascii_lowercase();
        validate_hostname(&hostname).map_err(|r| {
            error(
                ErrorKind::BadRequest,
                &r.0,
                format!("{hostname:?} is not a hostname."),
            )
        })?;
        let gateway = backend(RouteKind::HttpRoute);
        if change.parent.is_some()
            && certificate.is_some()
            && !gateway.supports(Feature::ChosenCertificate)
        {
            return Err(unsupported(
                Feature::ChosenCertificate,
                gateway,
                "its certificate comes from the Gateway's listener. Choose a certificate only for \
                 a domain on an Ingress.",
            ));
        }
        self.workload(reference)?;
        let endpoints: Vec<(String, Option<i32>)> = self
            .project
            .services
            .iter()
            .find(|s| s.workload.kind == reference.kind && s.workload.name == reference.name)
            .map_or_else(Vec::new, |s| {
                self.project
                    .endpoints_of(s)
                    .map(|e| (e.name.clone(), e.ports.first().map(|p| p.port)))
                    .collect()
            });
        let Some((service, port)) = endpoints.first().cloned() else {
            return Err(error(
                ErrorKind::Invalid,
                "no_service",
                format!(
                    "{} has no Kubernetes Service, so nothing can route to it; add a port first.",
                    reference.name
                ),
            ));
        };
        self.refuse_unreadable_routes("which hostnames it routes")?;
        if self.hostname_in_use(&hostname) {
            return Err(error(
                ErrorKind::Conflict,
                "domain_exists",
                format!("{hostname} already routes somewhere in this project."),
            ));
        }
        let parent = Self::new_route_parent(change);
        if let Some(parent) = parent {
            self.check_parent(parent, &hostname)?;
        }
        match certificate {
            Some(CertificateSource::Issuer { name }) => {
                self.check_chosen_issuer(name, &hostname)?;
            }
            Some(CertificateSource::Own { .. }) => {
                self.checked(&hostname)?;
            }
            None => {}
        }
        self.impact.insert(reference.clone());
        let names: BTreeSet<String> = endpoints.iter().map(|(n, _)| n.clone()).collect();
        let host = NewHost {
            hostname: &hostname,
            services: &names,
            certificate,
        };
        let new = NewRoute {
            name: &route_name(&reference.name, &hostname),
            service: &service,
            port: port.unwrap_or(80),
            parent,
        };
        if let Some(parent) = parent {
            if let Some(route) = self.joinable_http_route(&names, &hostname, Some(parent)) {
                return gateway.join(self, route.route_name(), route_json(route), &host);
            }
            return self.new_route(gateway, &new, &host);
        }
        let joins = |i: &Ingress| match certificate {
            None => true,
            Some(CertificateSource::Issuer { name }) => {
                i.metadata
                    .annotations
                    .as_ref()
                    .and_then(|a| a.get(CLUSTER_ISSUER))
                    == Some(name)
            }
            Some(CertificateSource::Own { .. }) => false,
        };
        // An Ingress that already routes to the workload.
        let ingress = self
            .input
            .snapshot
            .ingresses
            .iter()
            .filter(|i| joins(i) && maintenance_of(i).is_none())
            .filter(|i| !self.deletes("Ingress", i.metadata.name.as_deref().unwrap_or_default()))
            .find(|i| {
                i.spec
                    .iter()
                    .flat_map(|s| s.rules.iter().flatten())
                    .flat_map(|r| r.http.iter().flat_map(|h| h.paths.iter()))
                    .any(|p| {
                        p.backend
                            .service
                            .as_ref()
                            .is_some_and(|s| names.contains(&s.name))
                    })
            })
            .cloned();
        if let Some(object) = ingress {
            let name = object.metadata.name.clone().unwrap_or_default();
            return backend(RouteKind::Ingress).join(self, &name, to_json(&object)?, &host);
        }
        // An HTTPRoute that already routes to the workload, when it can take the certificate.
        if certificate.is_none_or(|_| gateway.supports(Feature::ChosenCertificate))
            && let Some(route) = self.joinable_http_route(&names, &hostname, None)
        {
            return gateway.join(self, route.route_name(), route_json(route), &host);
        }
        self.new_route(backend(RouteKind::Ingress), &new, &host)
    }

    /// The Gateway of a new domain's `HTTPRoute`; without one the domain joins or gets an Ingress.
    /// This is the one place that picks the kind of a new route: to prefer `HTTPRoute`, return a
    /// default Gateway here.
    const fn new_route_parent(change: &AddDomainChange) -> Option<&GatewayParent> {
        change.parent.as_ref()
    }

    /// Refuses `parent` when the Gateways could be read and none of its listeners accepts a
    /// route from the project for `hostname`.
    fn check_parent(&self, parent: &GatewayParent, hostname: &str) -> Result<(), PlanError> {
        let Some(gateways) = self.input.cluster.gateways else {
            return Ok(());
        };
        let shown = format!("{}/{}", parent.namespace, parent.name);
        let Some(gateway) = gateways
            .iter()
            .find(|g| g.namespace == parent.namespace && g.name == parent.name)
            .filter(|g| {
                parent
                    .section_name
                    .as_ref()
                    .is_none_or(|s| g.listeners.iter().any(|l| l.name == *s))
            })
        else {
            return Err(error(
                ErrorKind::Invalid,
                "gateway_refuses_route",
                format!("Gateway {shown} does not accept routes from this project."),
            ));
        };
        if !gateway.serves(parent.section_name.as_deref(), hostname) {
            return Err(error(
                ErrorKind::Invalid,
                "listener_hostname_mismatch",
                format!("No listener of Gateway {shown} serves {hostname}."),
            ));
        }
        Ok(())
    }

    /// An `HTTPRoute` that sends to Services `names` and can take `hostname`: attached to
    /// `parent` when given, and not showing the maintenance page or redirecting, as the new
    /// hostname would do the same. A route whose Gateway listeners cannot serve the hostname is
    /// left out, as Gateway API ignores such a hostname.
    fn joinable_http_route(
        &self,
        names: &BTreeSet<String>,
        hostname: &str,
        parent: Option<&GatewayParent>,
    ) -> Option<&'a httproutes::HttpRoute> {
        let namespace = self.input.snapshot.namespace.as_str();
        let server = self.page_server().ok();
        self.input
            .http_routes
            .iter()
            .filter(|route| {
                !self.deletes(
                    "HTTPRoute",
                    route.metadata.name.as_deref().unwrap_or_default(),
                ) && route.routes_to(|name| names.contains(name))
            })
            .filter(|route| {
                redirect_rule(route).is_none() && !shows_maintenance(route, server.as_ref())
            })
            .filter(|route| {
                parent.is_none_or(|p| {
                    route.spec.parent_refs.iter().flatten().any(|r| {
                        ParentKey::from(r).gateway(namespace)
                            == Some((p.namespace.as_str(), p.name.as_str()))
                            && r.section_name == p.section_name
                    })
                })
            })
            .find(|route| self.listeners_serve(route, hostname))
    }

    /// Whether a Gateway listener of `route` may serve `hostname`: false only when every Gateway
    /// parent is known and none of its listeners serves it.
    fn listeners_serve(&self, route: &httproutes::HttpRoute, hostname: &str) -> bool {
        let Some(gateways) = self.input.cluster.gateways else {
            return true;
        };
        let namespace = self.input.snapshot.namespace.as_str();
        let mut parents = route
            .spec
            .parent_refs
            .iter()
            .flatten()
            .filter_map(|r| {
                ParentKey::from(r)
                    .gateway(namespace)
                    .map(|g| (g, r.section_name.as_deref()))
            })
            .peekable();
        if parents.peek().is_none() {
            return true;
        }
        parents.any(|((ns, name), section)| {
            gateways
                .iter()
                .find(|g| g.namespace == ns && g.name == name)
                .is_none_or(|g| g.serves(section, hostname))
        })
    }

    /// Makes route `new` for `host` with `backend`, unless its name is taken.
    fn new_route(
        &mut self,
        backend: &dyn RouteBackend,
        new: &NewRoute<'_>,
        host: &NewHost<'_>,
    ) -> Result<(), PlanError> {
        let taken = self
            .input
            .snapshot
            .ingresses
            .iter()
            .any(|i| i.metadata.name.as_deref() == Some(new.name))
            || self
                .input
                .http_routes
                .iter()
                .any(|r| r.route_name() == new.name);
        if taken {
            return Err(error(
                ErrorKind::Conflict,
                "route_name_taken",
                format!("A route named {} already exists.", new.name),
            ));
        }
        backend.create(self, new, host)
    }

    /// Lists `hostname` for HTTPS on Ingress `index`, with the certificate the person chose.
    pub(crate) fn secure(
        &mut self,
        index: usize,
        ingress: &str,
        hostname: &str,
        certificate: Option<&CertificateSource>,
    ) -> Result<(), PlanError> {
        match certificate {
            None => {
                let operations = self.https(index, ingress, hostname)?;
                self.patch(index, operations)
            }
            Some(CertificateSource::Issuer { name }) => {
                self.use_issuer(index, ingress, hostname, name)
            }
            Some(CertificateSource::Own { .. }) => self.use_own(index, ingress, hostname),
        }
    }

    /// The operations that list `hostname` for HTTPS on Ingress `index` (named `ingress`), where
    /// cert-manager can issue its certificate: through the issuer the Ingress names, else the
    /// chart's `ClusterIssuer` when the Ingress lists no certificates of its own. The hostname
    /// gets its own `tls` entry, so a host whose DNS is not ready does not hold up the others'
    /// renewals; the Secret is `<ingress>-tls` while that is free, as a new service's is.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn https(
        &mut self,
        index: usize,
        ingress: &str,
        hostname: &str,
    ) -> Result<Vec<Value>, PlanError> {
        let current = self.current(index);
        let annotations = meta_of(&current).annotations;
        let named = annotations
            .as_ref()
            .and_then(|a| a.get(CLUSTER_ISSUER).or_else(|| a.get(ISSUER)))
            .cloned();
        let tls = tls_of(&current);
        let mut operations = Vec::new();
        let unfit = named
            .as_deref()
            .or(self.input.settings.cluster_issuer)
            .filter(|issuer| !self.issuer_fits(issuer, hostname));
        if unfit.is_some() {
            self.warnings.push(Warning::HttpOnly {
                hostname: hostname.to_owned(),
                reason: HttpOnlyReason::WildcardNeedsDns01,
                route: None,
            });
            return Ok(operations);
        }
        let issuer = match (named, self.input.settings.cluster_issuer) {
            (Some(issuer), _) => issuer,
            (None, _) if !tls.is_empty() => {
                self.warnings.push(Warning::HttpOnly {
                    hostname: hostname.to_owned(),
                    reason: HttpOnlyReason::CertificatesElsewhere,
                    route: Some(ingress.to_owned()),
                });
                return Ok(operations);
            }
            (None, Some(issuer)) => {
                self.claim(
                    index,
                    &[
                        Step::field("metadata"),
                        Step::field("annotations"),
                        Step::field(CLUSTER_ISSUER),
                    ],
                    "annotations",
                )?;
                operations.push(if annotations.is_some() {
                    add(
                        &pointer(&["metadata", "annotations", CLUSTER_ISSUER]),
                        json!(issuer),
                    )
                } else {
                    add("/metadata/annotations", json!({ CLUSTER_ISSUER: issuer }))
                });
                issuer.to_owned()
            }
            (None, None) => {
                self.warnings.push(Warning::HttpOnly {
                    hostname: hostname.to_owned(),
                    reason: HttpOnlyReason::NoIssuer,
                    route: None,
                });
                return Ok(operations);
            }
        };
        let secret = issued_secret_name(ingress, hostname, &tls);
        self.claim(index, &[Step::field("spec"), Step::field("tls")], "tls")?;
        let entry = to_json(&IngressTLS {
            hosts: Some(vec![hostname.to_owned()]),
            secret_name: Some(secret),
        })?;
        operations.push(if current.pointer("/spec/tls").is_some() {
            add("/spec/tls/-", entry)
        } else {
            add("/spec/tls", json!([entry]))
        });
        self.warnings.push(Warning::HttpsCertificate {
            hostname: hostname.to_owned(),
            issuer,
        });
        Ok(operations)
    }

    /// The route object `route`, its metadata and the Services it routes to.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn route(
        &self,
        route: &RouteRef,
    ) -> Result<(Value, ObjectMeta, BTreeSet<String>), PlanError> {
        let named = |meta: &ObjectMeta| meta.name.as_deref() == Some(route.name.as_str());
        let object = match route.kind {
            RouteKind::Ingress => self
                .input
                .snapshot
                .ingresses
                .iter()
                .find(|i| named(&i.metadata))
                .map(to_json)
                .transpose()?,
            RouteKind::HttpRoute => {
                let found = self.input.http_routes.iter().find(|r| named(&r.metadata));
                if let Some(unread) = found.filter(|r| !r.spec_reads()) {
                    return Err(error(
                        ErrorKind::Invalid,
                        "unreadable_route",
                        format!(
                            "HTTPRoute {} does not read ({}), so Zeabur cannot change it. Fix the route with kubectl first.",
                            route.name,
                            unread
                                .errors
                                .iter()
                                .flat_map(zeabur_model::Status::causes)
                                .map(|c| c.field.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    ));
                }
                found.map(route_json)
            }
        }
        .ok_or_else(|| {
            error(
                ErrorKind::NotFound,
                "unknown_route",
                format!("There is no route named {}.", route.name),
            )
        })?;
        let services = route.kind.services(&object)?;
        let meta = meta_of(&object);
        Ok((object, meta, services))
    }

    fn route_index(&mut self, route: &RouteRef) -> Result<usize, PlanError> {
        let (object, meta, services) = self.route(route)?;
        Self::refuse_managed(&meta, route.kind.kind_name(), &route.name)?;
        let behind = self.behind(&services);
        self.impact.extend(behind);
        let index = self.working(route.kind.target(&route.name), object);
        let field = route.kind.hosts_field();
        self.claim(index, &[Step::field("spec"), Step::field(field)], field)?;
        Ok(index)
    }

    fn rename_domain(&mut self, route: &RouteRef, from: &str, to: &str) -> Result<(), PlanError> {
        let to = to.to_ascii_lowercase();
        validate_hostname(&to).map_err(|r| {
            error(
                ErrorKind::BadRequest,
                &r.0,
                format!("{to:?} is not a hostname."),
            )
        })?;
        self.refuse_unreadable_routes("which hostnames it routes")?;
        if self.hostname_in_use(&to) {
            return Err(error(
                ErrorKind::Conflict,
                "domain_exists",
                format!("{to} already routes somewhere in this project."),
            ));
        }
        let index = self.route_index(route)?;
        let (operations, tls_changed) =
            backend(route.kind).rename_host(&self.current(index), from, &to)?;
        if operations.is_empty() {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_host",
                format!("{} does not route {from}.", route.name),
            ));
        }
        if tls_changed {
            self.warnings.push(Warning::TlsHostChanged {
                route: route.name.clone(),
                hostname: to,
            });
        }
        self.patch(index, operations)?;
        self.end_maintenance_ingress(route, from)
    }

    pub(crate) fn remove_domain(
        &mut self,
        route: &RouteRef,
        hostname: &str,
    ) -> Result<(), PlanError> {
        if self.last_host(route, hostname)? {
            return self.delete_route(route, hostname);
        }
        let index = self.route_index(route)?;
        let operations = backend(route.kind).remove_host(&self.current(index), hostname)?;
        if operations.is_empty() {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_host",
                format!("{} does not route {hostname}.", route.name),
            ));
        }
        self.patch(index, operations)?;
        self.end_maintenance_ingress(route, hostname)
    }

    /// Whether `hostname` is all that `route` routes, after the edits so far.
    fn last_host(&self, route: &RouteRef, hostname: &str) -> Result<bool, PlanError> {
        let target = route.kind.target(&route.name);
        let current = match self.objects.iter().find(|w| w.target == target) {
            Some(working) => working.current.clone(),
            None => self.route(route)?.0,
        };
        backend(route.kind).is_last_host(&current, hostname)
    }

    /// Deletes `route`, whose last hostname is `hostname`. The garbage collector deletes the
    /// maintenance Ingress it owns.
    fn delete_route(&mut self, route: &RouteRef, hostname: &str) -> Result<(), PlanError> {
        let (_, _, services) = self.route(route)?;
        self.delete(&route.kind.resource(), &route.name, None)?;
        let behind = self.behind(&services);
        self.impact.extend(behind);
        self.warnings.push(Warning::RouteDeleted {
            route: ObjectName::of(route.kind.kind_name(), &route.name),
            hostname: hostname.to_owned(),
        });
        Ok(())
    }
    // ── Restarts and the result ──────────────────────────────────────────────────────────────

    fn restart(&mut self, reference: &WorkloadRef) -> Result<(), PlanError> {
        let found = self.workload(reference)?;
        let object = workload_json(found)?;
        let target = workload_target(found);
        let now = self.input.now.to_owned();
        let index = self.working(target, object);
        let mut metadata: Vec<&str> = reference.kind.pod_template_path().to_vec();
        metadata.push("metadata");
        let operations = restarted_at(&self.current(index), &metadata, &now);
        self.patch(index, operations)
    }

    fn finish(mut self) -> Result<Plan, PlanError> {
        for reference in std::mem::take(&mut self.restarts) {
            self.restart(&reference)?;
        }
        let mut objects = Vec::new();
        for (index, working) in self.objects.into_iter().enumerate() {
            let merge = self.merges.remove(&index);
            let keys = self.keys.remove(&index);
            if (merge.is_some() || keys.is_some())
                && (working.deleted || !working.operations.is_empty() || working.original.is_none())
            {
                return Err(error(
                    ErrorKind::BadRequest,
                    "secret_changed_twice",
                    format!(
                        "Secret {} has key changes and another change; plan them apart.",
                        working.target.name
                    ),
                ));
            }
            let resource_version = working
                .original
                .as_ref()
                .and_then(|o| meta_of(o).resource_version);
            if working.deleted {
                objects.push(crate::delete::deletion(working)?);
                continue;
            }
            let after_from_dry_run = keys.is_some();
            let write = if let Some(merge) = merge {
                Write::MergePatch { body: merge.body() }
            } else if let Some(keys) = keys {
                let mut operations = keys.operations();
                operations.splice(0..0, precondition(working.original.as_ref()));
                Write::Patch { operations }
            } else if working.original.is_none() {
                Write::Create {
                    body: working.current.clone(),
                }
            } else {
                let mut operations = Vec::with_capacity(working.operations.len() + 1);
                operations.extend(precondition(working.original.as_ref()));
                operations.extend(working.operations);
                Write::Patch { operations }
            };
            let change = self
                .created
                .iter()
                .find(|(target, _)| *target == working.target)
                .map(|(_, index)| *index);
            let before = working.original.as_ref().map(shown);
            let after = Some(shown(&working.current));
            let changes = diff(working.original.as_ref(), &working.current);
            objects.push(PlannedObject {
                target: working.target,
                before_yaml: yaml(before.as_ref()),
                after_yaml: yaml(after.as_ref()),
                before,
                after,
                changes,
                owners: working.owners,
                resource_version,
                write,
                fill: self.fills.remove(&index),
                change,
                warnings: Vec::new(),
                raw_after: working.current,
                after_from_dry_run,
            });
        }
        Ok(Plan {
            objects,
            impact: self.impact.into_iter().collect(),
            warnings: self.warnings,
        })
    }
}

/// The `test` that pins a patch to the object its plan read.
///
/// An object with `metadata.generation` is pinned by it, as the server raises it only when the spec
/// changes [k8s-conventions-metadata], so a controller writing status [k8s-status-subresource] does
/// not make the plan stale. Every value the patch replaces or removes is tested as well. An object
/// without a generation is pinned by its `resourceVersion` [k8s-resource-version].
///
/// [k8s-conventions-metadata]: https://github.com/kubernetes/community/blob/master/contributors/devel/sig-architecture/api-conventions.md#metadata
/// [k8s-status-subresource]: https://kubernetes.io/docs/tasks/extend-kubernetes/custom-resources/custom-resource-definitions/#status-subresource
/// [k8s-resource-version]: https://kubernetes.io/docs/reference/using-api/api-concepts/#resource-versions
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn precondition(original: Option<&Value>) -> Option<Value> {
    let original = original?;
    if let Some(generation) = original
        .pointer("/metadata/generation")
        .filter(|g| g.is_i64() || g.is_u64())
    {
        return Some(test("/metadata/generation", generation.clone()));
    }
    original
        .pointer("/metadata/resourceVersion")
        .filter(|v| v.is_string())
        .map(|version| test("/metadata/resourceVersion", version.clone()))
}

/// `object` as a person may see it: the YAML view's trimming and hiding
/// ([`zeabur_graph::manifest::clean`]), so a plan and the object's page show the same text.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) fn shown(object: &Value) -> Value {
    zeabur_graph::manifest::clean(object)
}

/// A shown object as the object's YAML view writes it ([`zeabur_graph::manifest::to_yaml`]).
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) fn yaml(object: Option<&Value>) -> Option<String> {
    object.and_then(|o| zeabur_graph::manifest::to_yaml(o).ok())
}

/// `route` as the plan's working object: the object as listed, with the `apiVersion` and `kind`
/// that a list leaves out of its items, and every field Zeabur does not read.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) fn route_json(route: &httproutes::HttpRoute) -> Value {
    let mut object = route.raw.clone();
    if let Some(fields) = object.as_object_mut() {
        fields.insert(
            "apiVersion".to_owned(),
            json!(format!("{GATEWAY_GROUP}/v1")),
        );
        fields.insert("kind".to_owned(), json!("HTTPRoute"));
    }
    object
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) fn to_json<T: serde::Serialize>(object: &T) -> Result<Value, PlanError> {
    serde_json::to_value(object)
        .map_err(|e| error(ErrorKind::Invalid, "unreadable_object", e.to_string()))
}

/// The name and index of `container` in `found`'s pod, or of its only container.
pub(crate) fn container_at(
    found: Workload<'_>,
    reference: &WorkloadRef,
    container: Option<&str>,
) -> Result<(String, usize), PlanError> {
    let containers: Vec<&str> = found.pod_spec().map_or_else(Vec::new, |s| {
        s.containers.iter().map(|c| c.name.as_str()).collect()
    });
    let name = match container {
        Some(name) => name.to_owned(),
        None if containers.len() == 1 => containers
            .first()
            .map_or_else(String::new, |c| (*c).to_owned()),
        None => {
            return Err(error(
                ErrorKind::BadRequest,
                "container_required",
                "The workload has several containers; name one.",
            ));
        }
    };
    let Some(position) = containers.iter().position(|c| *c == name) else {
        return Err(error(
            ErrorKind::NotFound,
            "unknown_container",
            format!("{} has no container {name}.", reference.name),
        ));
    };
    Ok((name, position))
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) fn workload_json(workload: Workload<'_>) -> Result<Value, PlanError> {
    match workload {
        Workload::CronJob(o) => to_json(o),
        Workload::DaemonSet(o) => to_json(o),
        Workload::Deployment(o) => to_json(o),
        Workload::Job(o) => to_json(o),
        Workload::StatefulSet(o) => to_json(o),
    }
}

pub(crate) fn workload_target(workload: Workload<'_>) -> Target {
    use k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
    use k8s_openapi::api::batch::v1::{CronJob, Job};
    let name = workload.name();
    match workload.kind() {
        WorkloadKind::CronJob => Target::of::<CronJob>(name),
        WorkloadKind::Job => Target::of::<Job>(name),
        WorkloadKind::DaemonSet => Target::of::<DaemonSet>(name),
        WorkloadKind::Deployment => Target::of::<Deployment>(name),
        WorkloadKind::StatefulSet => Target::of::<StatefulSet>(name),
    }
}

pub(crate) fn ingress_target(name: &str) -> Target {
    Target::of::<Ingress>(name)
}

pub(crate) fn http_route_target(name: &str) -> Target {
    Target {
        api_version: "gateway.networking.k8s.io/v1".to_owned(),
        kind: "HTTPRoute".to_owned(),
        plural: "httproutes".to_owned(),
        name: name.to_owned(),
    }
}

/// The `managedFields` steps of a workload's pod spec.
pub(crate) fn pod_spec_steps(kind: WorkloadKind) -> Vec<Step> {
    kind.pod_template_path()
        .iter()
        .chain(&["spec"])
        .map(|n| Step::field(n))
        .collect()
}

/// The operations that set [`RESTARTED_AT`] to `now` in the metadata at `metadata`, testing the
/// value it had when it was set before.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn restarted_at(object: &Value, metadata: &[&str], now: &str) -> Vec<Value> {
    let metadata_pointer = pointer(metadata);
    let mut annotation = metadata.to_vec();
    annotation.extend(["annotations", RESTARTED_AT]);
    let annotation_pointer = pointer(&annotation);
    match object.pointer(&metadata_pointer) {
        None => vec![add(
            &metadata_pointer,
            json!({"annotations": {RESTARTED_AT: now}}),
        )],
        Some(meta) if meta.get("annotations").is_none() => vec![add(
            &format!("{metadata_pointer}/annotations"),
            json!({RESTARTED_AT: now}),
        )],
        Some(_) => object.pointer(&annotation_pointer).map_or_else(
            || vec![add(&annotation_pointer, json!(now))],
            |before| {
                vec![
                    test(&annotation_pointer, before.clone()),
                    replace(&annotation_pointer, json!(now)),
                ]
            },
        ),
    }
}

#[cfg(test)]
mod class_tests {
    use zeabur_model::{WorkloadKind, WorkloadRef};

    use super::class_of;
    use crate::change::{AddDomainChange, Change, ChangeReads, PlanClass};
    use crate::checks::ResourceRef;

    fn restart() -> Change {
        Change::Restart {
            workload: WorkloadRef {
                kind: WorkloadKind::Deployment,
                name: "web".to_owned(),
            },
        }
    }

    fn resource(group: &str, resource: &str) -> ResourceRef {
        ResourceRef {
            group: group.to_owned(),
            version: "v1".to_owned(),
            resource: resource.to_owned(),
        }
    }

    fn delete(resource: ResourceRef, owned: bool) -> Change {
        Change::Delete {
            resource,
            name: "web".to_owned(),
            resource_version: None,
            owned,
            with: None,
        }
    }

    #[test]
    fn a_change_planned_alone_is_refused_with_others_by_its_class() {
        let debug = Change::DebugContainer {
            pod: "web-1".to_owned(),
            container: None,
        };
        for (first, code) in [
            (Change::Adopt, "namespace_change_alone"),
            (
                Change::CreateProject { display_name: None },
                "create_project_alone",
            ),
            (Change::DeleteProject, "delete_project_alone"),
            (Change::ForceDeleteProject, "delete_project_alone"),
            (debug, "terminal_change_alone"),
            (Change::ClusterTools, "terminal_change_alone"),
        ] {
            let mixed = class_of(&[first.clone(), restart()]).unwrap_err();
            assert_eq!(mixed.code, code, "{first:?}");
            assert_eq!(
                class_of(std::slice::from_ref(&first)).unwrap(),
                first.class()
            );
        }
    }

    #[test]
    fn changes_of_one_class_that_is_not_alone_are_planned_together() {
        assert_eq!(
            class_of(&[Change::Adopt, Change::Unadopt]).unwrap(),
            PlanClass::Namespace
        );
        assert_eq!(
            class_of(&[restart(), restart()]).unwrap(),
            PlanClass::Objects
        );
        let twice = class_of(&[Change::ClusterTools, Change::ClusterTools]).unwrap_err();
        assert_eq!(twice.code, "terminal_change_alone");
    }

    #[test]
    fn only_a_request_that_adds_a_domain_reads_the_gateways() {
        let add = Change::AddDomain(AddDomainChange {
            workload: WorkloadRef {
                kind: WorkloadKind::Deployment,
                name: "web".to_owned(),
            },
            hostname: "shop.example.com".to_owned(),
            certificate: None,
            parent: None,
        });
        assert!(ChangeReads::of(&[restart(), add]).gateways);
        assert!(!ChangeReads::of(&[restart()]).gateways);
    }

    #[test]
    fn an_edit_reads_the_config_reloader_only_for_a_configmap_or_secret() {
        let edit = |resource| Change::Edit {
            resource,
            name: "web".to_owned(),
            yaml: String::new(),
            spec_only: false,
        };
        assert!(edit(resource("", "secrets")).reads().config_reload);
        assert!(!edit(resource("apps", "deployments")).reads().config_reload);
    }

    #[test]
    fn deleting_with_what_it_owns_reads_replica_sets_for_a_workload_and_made_objects_otherwise() {
        let workload = delete(resource("apps", "statefulsets"), true).reads();
        assert!(workload.replica_sets && !workload.made);
        let database = delete(resource("example.com", "databases"), true).reads();
        assert!(database.made && !database.replica_sets);
        let alone = delete(resource("apps", "statefulsets"), false).reads();
        assert_eq!(alone, ChangeReads::default());
        assert!(
            delete(resource("apps", "deployments"), false)
                .reads()
                .replica_sets
        );
    }
}
