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
//! - **Objects Helm, Argo CD or Flux manage** may be restarted but not edited or deleted. A write
//!   that takes a field one of them owns is refused by its dry run ([`PlannedObject::answered`]).

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use json_patch::PatchOperation;
use k8s_openapi::api::core::v1::ServiceAccount;
use k8s_openapi::api::networking::v1::Ingress;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde_json::{Value, json};
use zeabur_graph::{Snapshot, Workload, workloads};
use zeabur_model::adapters::gateway::Attachable;
use zeabur_model::adapters::provenance::{Tool, detect_tool};
use zeabur_model::kernel::names::Conventions;
use zeabur_model::{
    GATEWAY_GROUP, Message, Project, WorkloadKind, WorkloadRef, http_route as httproutes,
};

use crate::certificates::{CheckedCertificate, IssuerRead};
use crate::change::{
    Change, FieldManager, Fill, Plan, PlanClass, PlanRequest, PlannedObject, Target, Warning, Write,
};
use crate::checks::ResourceRef;
use crate::create::ServedKind;
use crate::json::{add, apply_patch, meta_of, pointer, remove, replace, test};
use crate::project::DEFAULT_ACCOUNT;
use crate::releases::Release;
use crate::resume::ResumedObject;
use crate::rules::{diff, managed_code};
use crate::servers::Server;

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
    pub reads: &'a Reads<'a>,
    /// What the API knows of the cluster.
    pub cluster: ClusterInputs<'a>,
    /// Zeabur's settings a plan writes into objects.
    pub settings: PlanSettings<'a>,
}

/// What the API read or checked for the request's changes.
#[derive(Debug, Clone, Copy)]
pub struct Reads<'a> {
    /// Project resources the person could not list.
    pub unreadable: &'a [zeabur_model::Status],
    /// Permissions observed in a replica, by change index.
    pub file_modes: &'a BTreeMap<usize, i32>,
    /// The objects the request edits as YAML or deletes, as read.
    pub objects: &'a [Fetched],
    /// The project's `BuildRun` objects, when the list was read.
    pub build_runs: Option<&'a [Fetched]>,
    /// The person could not list Builds or `BuildRuns` when deleting a service.
    pub builds_refused: bool,
    /// Secrets read for YAML edits or to check that a new key is free, by name.
    pub secret_values: &'a BTreeMap<String, BTreeMap<String, Vec<u8>>>,
    /// The releases of the workloads the request rolls back.
    pub releases: &'a BTreeMap<WorkloadRef, Vec<Release>>,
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
    /// The owners of other kinds that the project's objects name, such as a `MaxScale` or a
    /// `Certificate`, when the request deletes an object: what they own goes with their own owner.
    pub owners: &'a [zeabur_graph::OwnerObject],
}

static NO_SECRET_VALUES: BTreeMap<String, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
static NO_RELEASES: BTreeMap<WorkloadRef, Vec<Release>> = BTreeMap::new();
static NO_ISSUERS: BTreeMap<String, IssuerRead> = BTreeMap::new();
static NO_CERTIFICATES: BTreeMap<String, CheckedCertificate> = BTreeMap::new();
static NO_TEXTS: BTreeMap<String, String> = BTreeMap::new();
static NO_MODES: BTreeMap<usize, i32> = BTreeMap::new();

/// Nothing read.
static NOTHING_READ: Reads<'static> = Reads {
    unreadable: &[],
    file_modes: &NO_MODES,
    objects: &[],
    build_runs: None,
    builds_refused: false,
    owners: &[],
    secret_values: &NO_SECRET_VALUES,
    releases: &NO_RELEASES,
    reclaim_policies: &NO_TEXTS,
    namespace: None,
    deletion: None,
    issuers: &NO_ISSUERS,
    certificates: &NO_CERTIFICATES,
    known_hosts: &NO_TEXTS,
    made: None,
};

impl Default for Reads<'_> {
    /// Nothing read.
    fn default() -> Self {
        NOTHING_READ
    }
}

/// What the API knows of the cluster.
#[derive(Debug, Clone, Copy)]
pub struct ClusterInputs<'a> {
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
    /// gets its `NetworkPolicy`. `None` when the namespaces could not be read.
    pub platform_namespaces: Option<bool>,
    /// The namespace role of Zeabur Builder.
    pub builder_role: &'a zeabur_model::kernel::builder::BuilderRole,
    /// The project's bindings, empty for a new project.
    pub role_bindings: &'a [zeabur_model::kernel::builder::RoleBinding],
    /// Both access reviews permit a new binding.
    pub can_allow_builds: bool,
    /// Whether a list of what may use an object of the project (its pods and workloads) could not
    /// be read: an object that seems unused may be in use.
    pub users_unread: bool,
    /// The largest allocatable memory and CPU of one node, which a build limit may not pass;
    /// `None` when the nodes could not be read.
    pub node_capacity: Option<&'a NodeCapacity>,
    /// The nodes a service can be placed on; `None` when they were not read.
    pub servers: Option<&'a [Server]>,
}

impl Default for ClusterInputs<'_> {
    /// No Gateways or `StorageClasses`, no served kinds, and nothing else known.
    fn default() -> Self {
        Self {
            gateways: Some(&[]),
            storage_classes: Some(&[]),
            reloader: None,
            kinds: &[],
            platform_namespaces: Some(false),
            builder_role: &zeabur_model::kernel::builder::BuilderRole::Absent,
            role_bindings: &[],
            can_allow_builds: false,
            users_unread: false,
            node_capacity: None,
            servers: None,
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
    /// `Build` Zeabur writes gets no link to its service's Deployments tab.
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
            reads: &NOTHING_READ,
            cluster: ClusterInputs::default(),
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
    /// The object already is as the change asks.
    Unchanged,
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

impl From<crate::json::ReadError> for PlanError {
    /// A field that does not read refuses the plan as `unreadable_object`, naming the field.
    fn from(read: crate::json::ReadError) -> Self {
        let mut field = String::new();
        for token in read.pointer.split('/').skip(1) {
            let token = token.replace("~1", "/").replace("~0", "~");
            if token.parse::<usize>().is_ok() {
                field.push('[');
                field.push_str(&token);
                field.push(']');
            } else {
                if !field.is_empty() {
                    field.push('.');
                }
                field.push_str(&token);
            }
        }
        Self {
            field: (!field.is_empty()).then_some(field),
            ..error(ErrorKind::Invalid, "unreadable_object", read.to_string())
        }
    }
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

/// A refusal a client words from `summary` and `fix`.
pub(crate) fn refusal(
    kind: ErrorKind,
    code: &str,
    detail: String,
    summary: Message,
    fix: Message,
) -> PlanError {
    PlanError {
        words: Some(Box::new(Words { summary, fix })),
        ..error(kind, code, detail)
    }
}

impl From<zeabur_graph::fields::FieldsError> for PlanError {
    fn from(unread: zeabur_graph::fields::FieldsError) -> Self {
        error(ErrorKind::Invalid, "unreadable_object", unread.to_string())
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
    pub(crate) operations: Vec<PatchOperation>,
    /// The write deletes the object.
    pub(crate) deleted: bool,
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) struct Planner<'a> {
    pub(crate) input: Input<'a>,
    /// The objects of the plan an earlier apply of the changes stopped in; empty for a first plan.
    pub(crate) resume: &'a [ResumedObject],
    pub(crate) conventions: &'a Conventions,
    pub(crate) project: Project,
    /// What ties the snapshot's objects to its workloads and pods.
    pub(crate) evidence: zeabur_graph::Evidence,
    workloads: OnceCell<Vec<Workload<'a>>>,
    pub(crate) objects: Vec<Working>,
    /// Working routes whose only edits so far remove hostnames.
    pub(crate) host_removals: BTreeSet<usize>,
    pub(crate) restarts: BTreeSet<WorkloadRef>,
    /// The variables that changed, by `Build`.
    pub(crate) build_env: BTreeMap<String, crate::built_service::BuildEnv>,
    pub(crate) impact: BTreeSet<WorkloadRef>,
    pub(crate) warnings: Vec<Warning>,
    /// The objects `create` changes make and `edit` changes write, with the index of their change.
    pub(crate) made_by: Vec<(Target, usize)>,
    /// The objects the request's `create` changes give, read before any change is planned.
    pub(crate) requested: Vec<Value>,
    /// The merge patch of a Secret a copy writes, by object index: the `stringData` keys the apply
    /// fills in, and the labels and annotations it sets.
    pub(crate) merges: BTreeMap<usize, Merge>,
    /// The key changes of a Secret, by object index.
    pub(crate) keys: BTreeMap<usize, KeyChanges>,
    /// The Secret values the apply fills in, by object index.
    pub(crate) fills: BTreeMap<usize, Vec<Fill>>,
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
    file: bool,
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
    fn operations(self) -> Vec<PatchOperation> {
        let mut operations = Vec::new();
        if !self.set.is_empty() {
            operations.push(add("/stringData", json!(self.set)));
        }
        if self.file {
            operations.push(add("/data/file", json!(files::placeholder())));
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
    fn body(self, version: Option<&str>) -> Value {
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
        if let Some(version) = version {
            metadata.insert("resourceVersion".to_owned(), Value::from(version));
        }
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
        PlanClass::UpgradeTemplate => (
            "upgrade_template_alone",
            "A template's upgrade is planned on its own.",
        ),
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
pub fn plan_with(
    input: Input<'_>,
    request: &PlanRequest,
    conventions: &Conventions,
) -> Result<Plan, PlanError> {
    plan_of(input, request, &[], &BTreeSet::new(), conventions)
}

/// The [`plan`] of what is left of `request` after an apply of it stopped: `resume` holds the
/// objects of the plan that stopped (the `resume` module).
///
/// # Errors
///
/// As [`plan`].
pub fn plan_left(
    input: Input<'_>,
    request: &PlanRequest,
    resume: &[ResumedObject],
) -> Result<Plan, PlanError> {
    let mut made = BTreeSet::new();
    let mut refused = None;
    let mut assumed = false;
    loop {
        let refusal = match plan_of(input, request, resume, &made, &Conventions::ZEABUR) {
            Ok(plan) if !assumed || crate::resume::all_planned(&plan, resume) => {
                return Ok(plan);
            }
            Ok(_) => return Err(refused.unwrap_or_else(no_changes)),
            Err(refusal) => refusal,
        };
        let change = refusal
            .change
            .and_then(|index| Some((index, request.changes.get(index)?)));
        match change {
            Some((index, _)) if crate::resume::as_asked(resume, &refusal) && made.insert(index) => {
            }
            Some((index, change))
                if crate::resume::made_before(resume, change, &refusal) && made.insert(index) =>
            {
                assumed = true;
                refused.get_or_insert(refusal);
            }
            _ => return Err(refused.unwrap_or(refusal)),
        }
    }
}

fn no_changes() -> PlanError {
    error(
        ErrorKind::BadRequest,
        "no_changes",
        "The plan has no changes.",
    )
}

/// Plans the changes of `request`, but those of `made` (by index), which are done.
fn plan_of(
    input: Input<'_>,
    request: &PlanRequest,
    resume: &[ResumedObject],
    made: &BTreeSet<usize>,
    conventions: &Conventions,
) -> Result<Plan, PlanError> {
    if request.changes.is_empty() {
        return Err(no_changes());
    }
    class_of(&request.changes)?;
    let mut planner = Planner {
        input,
        resume,
        conventions,
        project: zeabur_graph::project_with(input.snapshot, conventions),
        evidence: zeabur_graph::evidence(input.snapshot),
        workloads: OnceCell::new(),
        objects: Vec::new(),
        host_removals: BTreeSet::new(),
        restarts: BTreeSet::new(),
        build_env: BTreeMap::new(),
        impact: BTreeSet::new(),
        warnings: Vec::new(),
        made_by: Vec::new(),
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
    let mut gone = Vec::new();
    let mut updates = BTreeMap::new();
    for index in crate::create::order(&request.changes) {
        let Some(change) = request.changes.get(index) else {
            continue;
        };
        if made.contains(&index) {
            continue;
        }
        if let Some(uid) = planner.deleted_before(change)? {
            gone.push(uid);
            continue;
        }
        planner.change(change, index).map_err(|e| PlanError {
            change: Some(index),
            ..e
        })?;
        if let Change::AutoUpdate { workload, update } = change {
            updates.insert(workload, (index, update));
        }
    }
    for (workload, (index, update)) in updates {
        if let crate::change::Update::Image { policy, .. } = update {
            planner
                .check_image_policy(workload, *policy)
                .map_err(|e| PlanError {
                    change: Some(index),
                    ..e
                })?;
        }
    }
    planner.write_build_env()?;
    if !gone.is_empty() || !made.is_empty() {
        planner.delete_left(&gone)?;
    }
    let mut plan = planner.finish()?;
    crate::built_service::secrets_beside_builds(&mut plan.objects);
    crate::resume::leave_out_deleted(&mut plan, resume);
    Ok(plan)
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
            Change::KeepFile {
                workload,
                container,
                path,
                content,
                secret,
                resource_version,
            } => self.keep_file(
                workload,
                container,
                path,
                content,
                *secret,
                index,
                resource_version.as_deref(),
            ),
            Change::StopKeepingFile {
                workload,
                container,
                path,
            } => self.stop_keeping_file(workload, container, path),
            Change::Data {
                kind,
                name,
                changes,
                resource_version,
            } => self.data(*kind, name, changes, resource_version.as_deref()),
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
            Change::ChooseBuild {
                workload,
                container,
                build,
            } => self.choose_build(workload, container, build),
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
            Change::StartCommand {
                workload,
                container,
                set,
            } => self.start_command(workload, container.as_deref(), set.as_ref()),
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
            Change::Rebuild {
                build,
                cache_policy,
            } => self.rebuild(build, *cache_policy),
            Change::Upload { build } => self.upload(build),
            Change::BuildOptions(change) => self.build_options(change, index),
            Change::AutoUpdate { workload, update } => self.auto_update(workload, update),
            Change::SetServiceDisplayName {
                workload,
                display_name,
            } => self.service_display_name(workload, display_name.as_deref()),
            Change::SetRootDisplayName {
                resource,
                name,
                display_name,
            } => self.root_display_name(resource, name, display_name.as_deref()),
            Change::Group { workload, group } => self.group(workload, group.as_deref()),
            Change::Scale { workload, replicas } => self.scale(workload, *replicas),
            Change::ConfigReload { workload, enabled } => self.config_reload(workload, *enabled),
            Change::Servers(change) => self.servers(change),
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
                base,
                spec_only,
            } => {
                let target = self.edit(resource, name, yaml, base.as_deref(), *spec_only)?;
                self.made_by.push((target, index));
                Ok(())
            }
            Change::Delete {
                resource,
                name,
                resource_version,
                uid,
                owned,
                with,
            } => {
                if let Some(uid) = uid {
                    self.refuse_replaced(resource, name, uid)?;
                }
                self.delete_change(
                    resource,
                    name,
                    resource_version.as_deref(),
                    *owned,
                    with.as_deref(),
                )
            }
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
            Change::WarnRestricted => self.warn_restricted(),
            Change::SkipSuggestion {
                rule,
                about,
                skipped,
            } => self.skip_suggestion(*rule, about, *skipped),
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
                command: command.as_ref(),
                concurrency: *concurrency,
                keep_succeeded: *keep_succeeded,
                keep_failed: *keep_failed,
                paused: *paused,
            }),
            Change::PageServer(_)
            | Change::Template(_)
            | Change::UpgradeTemplate(_)
            | Change::Compose(_)
            | Change::CreateObjectStorage(_) => Err(error(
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

    fn restart_root(&mut self, resource: &ResourceRef, name: &str) -> Result<(), PlanError> {
        let index = self.root(resource, name)?;
        let operations = restarted_at(self.current(index), &["metadata"], self.input.now);
        self.patch(index, operations)
    }

    /// The working copy of an operator's owner root, which the request read.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn root(&mut self, resource: &ResourceRef, name: &str) -> Result<usize, PlanError> {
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
        Ok(self.working(target, object))
    }

    // ── Lookups ──────────────────────────────────────────────────────────────────────────────

    pub(crate) fn workloads(&self) -> &[Workload<'a>] {
        self.workloads
            .get_or_init(|| workloads(self.input.snapshot))
    }

    pub(crate) fn workload(&self, reference: &WorkloadRef) -> Result<Workload<'a>, PlanError> {
        let all = self.workloads();
        all.binary_search_by_key(&(reference.kind, reference.name.as_str()), |w| {
            (w.kind(), w.name())
        })
        .ok()
        .and_then(|at| all.get(at).copied())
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
            deleted: false,
        });
        self.objects.len() - 1
    }

    /// Object `index` after the edits so far.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn current(&self, index: usize) -> &Value {
        self.objects.get(index).map_or(&Value::Null, |w| &w.current)
    }

    /// Applies `operations` to object `index` now, so later edits see their effect.
    pub(crate) fn patch(
        &mut self,
        index: usize,
        operations: Vec<PatchOperation>,
    ) -> Result<(), PlanError> {
        let Some(working) = self.objects.get_mut(index) else {
            return Ok(());
        };
        working.current = apply_patch(&working.current, &operations)
            .map_err(|e| error(ErrorKind::Invalid, "patch_does_not_apply", e.to_string()))?;
        self.host_removals.remove(&index);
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
                        tool.name(),
                    ),
                )
            })
        })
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
        let operations = restarted_at(self.current(index), &metadata, &now);
        self.patch(index, operations)
    }

    fn finish(mut self) -> Result<Plan, PlanError> {
        for reference in std::mem::take(&mut self.restarts) {
            self.restart(&reference)?;
        }
        let mut objects: Vec<PlannedObject> = Vec::new();
        for (index, working) in self.objects.into_iter().enumerate() {
            check_unique(&objects, &working.target, &self.input.snapshot.namespace)?;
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
            let read = working.original.as_ref().map(meta_of).transpose()?;
            let ObjectMeta {
                resource_version,
                uid,
                ..
            } = read.unwrap_or_default();
            if working.deleted {
                objects.push(crate::delete::deletion(working)?);
                continue;
            }
            let after_from_dry_run = keys.is_some();
            let write = if let Some(merge) = merge {
                Write::MergePatch {
                    uid: uid.clone(),
                    body: merge.body(resource_version.as_deref()),
                }
            } else if let Some(keys) = keys {
                let mut operations = keys.operations();
                operations.splice(0..0, precondition(working.original.as_ref(), &[]));
                Write::patch(uid.as_deref(), operations)
            } else if working.original.is_none() {
                if working.target == Target::of::<ServiceAccount>(DEFAULT_ACCOUNT)
                    && objects.iter().any(|o| o.target.plural == "namespaces")
                {
                    // Kubernetes makes it in the new namespace too, before or after this write.
                    Write::Apply {
                        uid: None,
                        body: working.current.clone(),
                        field_manager: FieldManager::Zeabur,
                        take: Vec::new(),
                    }
                } else {
                    Write::create(working.current.clone())
                }
            } else {
                let mut operations = Vec::with_capacity(working.operations.len() + 1);
                operations.extend(precondition(working.original.as_ref(), &working.operations));
                operations.extend(working.operations);
                Write::patch(uid.as_deref(), operations)
            };
            let change = self
                .made_by
                .iter()
                .find(|(target, _)| *target == working.target)
                .map(|(_, index)| *index);
            let before = working.original.as_ref().map(shown);
            let after = Some(shown(&working.current));
            let changes = diff(working.original.as_ref(), &working.current);
            let planned = PlannedObject {
                target: working.target,
                before_yaml: yaml(before.as_ref()),
                after_yaml: yaml(after.as_ref()),
                before,
                after,
                changes,
                owners: Vec::new(),
                resource_version,
                uid,
                write,
                fills: self.fills.remove(&index).unwrap_or_default(),
                conflicts: Vec::new(),
                change,
                warnings: Vec::new(),
                waits: false,
                raw_before: working.original,
                after_from_dry_run,
            };
            // Put new disks first only after resolving the working object's index.
            if planned.target.kind == "PersistentVolumeClaim"
                && planned.change.is_none()
                && matches!(planned.write, Write::Create { .. })
            {
                objects.insert(0, planned);
            } else {
                objects.push(planned);
            }
        }
        Ok(Plan {
            objects,
            impact: self.impact.into_iter().collect(),
            warnings: self.warnings,
        })
    }
}

// Each write is dry-run alone, so two writes to one object could both pass.
fn check_unique(
    objects: &[PlannedObject],
    target: &Target,
    namespace: &str,
) -> Result<(), PlanError> {
    let key = target.object_key(namespace);
    if objects
        .iter()
        .any(|o| o.target.object_key(namespace) == key)
    {
        return Err(error(
            ErrorKind::BadRequest,
            "duplicate_object",
            format!("{} {} is in the plan twice.", target.kind, target.name),
        ));
    }
    Ok(())
}

/// The `test` that pins a patch to the object its plan read.
///
/// An object with `metadata.generation` is pinned by it, as the server raises it only when the spec
/// changes [k8s-conventions-metadata], so a controller writing status [k8s-status-subresource] does
/// not make the plan stale. Every value the patch replaces or removes is tested as well. An object
/// without a generation, or a patch adding missing metadata, uses `resourceVersion`
/// [k8s-resource-version].
///
/// [k8s-conventions-metadata]: https://github.com/kubernetes/community/blob/master/contributors/devel/sig-architecture/api-conventions.md#metadata
/// [k8s-status-subresource]: https://kubernetes.io/docs/tasks/extend-kubernetes/custom-resources/custom-resource-definitions/#status-subresource
/// [k8s-resource-version]: https://kubernetes.io/docs/reference/using-api/api-concepts/#resource-versions
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) fn precondition(
    original: Option<&Value>,
    operations: &[PatchOperation],
) -> Option<PatchOperation> {
    let original = original?;
    // Generation can stay the same when metadata changes. JSON Patch can't test absence.
    let adds_metadata = operations.iter().any(|op| {
        matches!(op, PatchOperation::Add(op) if op.path.as_str().starts_with("/metadata/")
            && op.path.resolve(original).is_err())
    });
    let version = original
        .pointer("/metadata/resourceVersion")
        .filter(|v| v.is_string());
    if (!adds_metadata || version.is_none())
        && let Some(generation) = original
            .pointer("/metadata/generation")
            .filter(|g| g.is_i64() || g.is_u64())
    {
        return Some(test("/metadata/generation", generation.clone()));
    }
    version.map(|v| test("/metadata/resourceVersion", v.clone()))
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

/// The operations that set [`RESTARTED_AT`] to `now` in the metadata at `metadata`, testing the
/// value it had when it was set before.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn restarted_at(object: &Value, metadata: &[&str], now: &str) -> Vec<PatchOperation> {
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

mod data;
mod domains;
mod environment;
mod files;

#[cfg(test)]
mod class_tests {
    use zeabur_model::{WorkloadKind, WorkloadRef};

    use super::class_of;
    use crate::change::{AddDomainChange, Change, ChangeReads, PlanClass, RouteKind, RouteRef};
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
            uid: None,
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
    fn domain_changes_read_the_gateways() {
        let add = Change::AddDomain(AddDomainChange {
            workload: WorkloadRef {
                kind: WorkloadKind::Deployment,
                name: "web".to_owned(),
            },
            hostname: "shop.example.com".to_owned(),
            route: None,
        });
        let rename = Change::RenameDomain {
            route: RouteRef {
                kind: RouteKind::HttpRoute,
                name: "web".into(),
            },
            from: "shop.example.com".into(),
            to: "store.example.com".into(),
        };
        assert!(ChangeReads::of(&[restart(), add]).gateways);
        assert!(ChangeReads::of(&[rename]).gateways);
        assert!(!ChangeReads::of(&[restart()]).gateways);
    }

    #[test]
    fn an_edit_reads_the_config_reloader_only_for_a_configmap_or_secret() {
        let edit = |resource| Change::Edit {
            resource,
            name: "web".to_owned(),
            yaml: String::new(),
            base: None,
            spec_only: false,
        };
        assert!(edit(resource("", "secrets")).reads().config_reload);
        assert!(!edit(resource("apps", "deployments")).reads().config_reload);
    }

    #[test]
    fn deleting_with_what_it_owns_reads_made_objects_for_anything_but_a_workload() {
        assert!(!delete(resource("apps", "statefulsets"), true).reads().made);
        assert!(
            delete(resource("example.com", "databases"), true)
                .reads()
                .made
        );
        let alone = delete(resource("apps", "statefulsets"), false).reads();
        assert_eq!(
            alone,
            ChangeReads {
                owners: true,
                ..ChangeReads::default()
            }
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_that_does_not_read_refuses_the_plan_and_names_the_field() {
        let error = PlanError::from(crate::json::ReadError {
            pointer: "/spec/template/spec/containers/0/volumeMounts".to_owned(),
            reason: "invalid type".to_owned(),
        });
        assert_eq!(error.code, "unreadable_object");
        assert_eq!(error.kind, ErrorKind::Invalid);
        assert_eq!(
            error.field.as_deref(),
            Some("spec.template.spec.containers[0].volumeMounts")
        );
    }
}
