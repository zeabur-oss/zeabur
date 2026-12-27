//! Every object of a project, of any kind, and each one as YAML.
//!
//! The projection knows the kinds that make up services (workloads, Services, Ingresses,
//! ConfigMaps, Secrets, PersistentVolumeClaims). A namespace holds more: autoscalers, disruption
//! budgets, network policies, service accounts, and custom resources such as certificates. These
//! endpoints show them all, as the person may read them.
//!
//! # Listing: kinds first
//!
//! `GET /projects/{p}/objects` asks discovery which namespaced resources the cluster serves and
//! answers every listable kind, with `access` as its list answered. Only some kinds are read,
//! metadata only (the form `kubectl get` uses for a table), a few at a time:
//!
//! - without parameters, the kinds a project usually holds (`CURATED`: workloads, Services,
//!   Ingresses and HTTPRoutes, ConfigMaps, Secrets, claims, network policies, service accounts,
//!   autoscalers and disruption budgets);
//! - with `?kinds=` (`<group>/<resource>`, `core` for the core group, comma-separated), only those
//!   kinds, generated ones included, so a client can open one kind for a single list;
//! - with `?all=true`, every kind that controllers do not generate.
//!
//! `?label=<key>=<value>` keeps only the objects with that label, as `kubectl get -l` does: the
//! objects a database made carry `zeabur.com/database: <name>`, so deleting it can find them.
//!
//! Other kinds come back with `listed: false`, `access: unknown` and no items, for a client to
//! read on demand. A kind refused when read is named in `unreadable`. Resources that are not
//! objects a person keeps (`metrics.k8s.io`'s measurements) and the core group's `events` (the same
//! events as `events.k8s.io`) are left out. Kinds that controllers create on their own (replica
//! sets, endpoint slices, controller revisions, leases, events, endpoints) are marked `generated`
//! and read only when named.
//!
//! # One object
//!
//! `GET /projects/{p}/objects/{group}/{version}/{resource}/{name}` (`core` for the empty group;
//! `{resource}` is the plural or the kind, so an `ObjectReference` opens without discovery) returns
//! the object as YAML without the server's bookkeeping, a Secret's values hidden (see
//! `zeabur_graph::manifest`), with the object's origin and the tool that manages it. The YAML
//! leaves out `status`, which is not something a person writes; it comes beside it as JSON.

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::RawQuery;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::StreamExt as _;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use zeabur_core::problem::{Denied, Kind, Problem, Status};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterError, DynamicObject, ResourceRef, ServedResource};
use zeabur_model::readiness::{self, Readiness};
use zeabur_model::{AccessReview, ObjectReference, Provenance};

use crate::error::{ApiError, Problems, get_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::Person;

#[expect(
    clippy::disallowed_types,
    reason = "the `status` of an object of any kind"
)]
type RawStatus = serde_json::Value;

/// How many kinds are listed at the same time.
const CONCURRENCY: usize = 8;
/// The path segment for the core group, whose name is empty.
pub(super) const CORE: &str = "core";

/// Kinds controllers create on their own, as `(group, resource)`.
pub(crate) const GENERATED: [(&str, &str); 6] = [
    ("apps", "replicasets"),
    ("apps", "controllerrevisions"),
    ("discovery.k8s.io", "endpointslices"),
    ("coordination.k8s.io", "leases"),
    ("events.k8s.io", "events"),
    ("", "endpoints"),
];

/// Kinds a project usually holds, read without being asked for, as `(group, resource)`.
pub(crate) const CURATED: [(&str, &str); 15] = [
    ("apps", "deployments"),
    ("apps", "statefulsets"),
    ("apps", "daemonsets"),
    ("batch", "jobs"),
    ("batch", "cronjobs"),
    ("", "services"),
    ("networking.k8s.io", "ingresses"),
    ("gateway.networking.k8s.io", "httproutes"),
    ("", "configmaps"),
    ("", "secrets"),
    ("", "persistentvolumeclaims"),
    ("networking.k8s.io", "networkpolicies"),
    ("", "serviceaccounts"),
    ("autoscaling", "horizontalpodautoscalers"),
    ("policy", "poddisruptionbudgets"),
];

/// The parameters of the objects list (for the description; parsed by hand like
/// [`crate::query`]).
#[expect(
    dead_code,
    reason = "describes the parameters in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, Default, utoipa::IntoParams)]
#[into_params(parameter_in = Query, rename_all = "camelCase")]
pub(crate) struct ObjectListParams {
    /// Kinds to read instead of the usual ones, as `<group>/<resource>` (`core` for the core
    /// group), comma-separated: `apps/replicasets,cert-manager.io/certificates`.
    kinds: Option<String>,
    /// `true`: read every kind that controllers do not generate ("scan all kinds").
    all: Option<bool>,
    /// Keep only the objects with this label, as `<key>=<value>`: `zeabur.com/database=pg`.
    label: Option<String>,
}

/// What the objects list reads.
#[derive(Debug, Default)]
struct ListQuery {
    kinds: BTreeSet<String>,
    all: bool,
    label: Option<(String, String)>,
}

impl ListQuery {
    fn keeps(&self, metadata: &ObjectMeta) -> bool {
        self.label.as_ref().is_none_or(|(key, value)| {
            metadata
                .labels
                .as_ref()
                .and_then(|l| l.get(key))
                .is_some_and(|v| v == value)
        })
    }
}

/// One object in a listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ObjectSummary {
    /// `projects/<p>/objects/<group>/<version>/<resource>/<name>`, `core` for the empty group.
    pub id: String,
    /// Its name.
    pub name: String,
    /// When it was created.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// The kind of its controlling owner, when it has one (`ReplicaSet` for a pod).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_kind: Option<String>,
}

/// The objects of one kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ObjectKind {
    /// The API group; empty for the core group.
    pub group: String,
    /// The version.
    pub version: String,
    /// The plural resource name.
    pub resource: String,
    /// The kind.
    pub kind: String,
    /// Controllers create these on their own; read only when named in `kinds`.
    pub generated: bool,
    /// One of the kinds a project usually holds, read without being asked for.
    pub curated: bool,
    /// Whether the person may list it, as the list answered: neither allowed nor denied when it
    /// was not listed.
    pub access: AccessReview,
    /// Whether it was read in this answer; when `false`, `items` is empty and says nothing.
    pub listed: bool,
    /// By name; empty when not `listed`.
    pub items: Vec<ObjectSummary>,
}

/// Every object of a project, by kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ObjectList {
    /// `projects/<p>/objects`.
    pub id: String,
    /// Every listable namespaced kind the cluster serves, read or not, by group then kind.
    pub items: Vec<ObjectKind>,
    /// Every kind that controllers do not generate was read (`?all=true`).
    pub scanned: bool,
    /// Kinds the person may not list.
    pub errors: Vec<Status>,
}

/// One object as YAML.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ObjectDocument {
    /// `projects/<p>/objects/<group>/<version>/<resource>/<name>`.
    pub id: String,
    /// The plural resource name.
    pub resource: String,
    /// The object as YAML, without the server's bookkeeping; a Secret with its `data` as the
    /// cluster stores it (base64).
    pub yaml: String,
    /// The object's `status` as the cluster reports it; absent when it has none or it is empty,
    /// and never for a Secret.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Object>)]
    pub status: Option<RawStatus>,
    /// Its kstatus readiness ([`zeabur_model::readiness::generic`]); absent when `status` is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readiness: Option<Readiness>,
    /// The type of the condition that fails the object, when `readiness` is failed because of one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed_condition: Option<String>,
    /// A Secret's `data`, each key with its value in base64, as in `yaml`; absent for any other
    /// kind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret_data: Option<BTreeMap<String, String>>,
    /// The object.
    pub origin: ObjectReference,
    /// The tool that manages it, if any.
    pub provenance: Provenance,
    /// Whether you may change it: one `SelfSubjectAccessReview` of a `patch` on it.
    pub can_edit: AccessReview,
    /// Whether you may delete it: one `SelfSubjectAccessReview` of a `delete` on it.
    pub can_delete: AccessReview,
    /// What of the object does not read: a `status` that does not read as conditions, which
    /// leaves `readiness` absent.
    pub errors: Vec<Status>,
}

/// The kstatus readiness of an object by the generic rule ([`readiness::generic`]) and the type
/// of the condition that fails it, if one does; or, when its `status` does not read as
/// conditions, an error that names it.
#[expect(
    clippy::disallowed_types,
    reason = "an object of any kind, read by the kstatus generic rule"
)]
fn explain(
    object: &DynamicObject,
    reference: &ResourceRef,
) -> (Option<Readiness>, Option<String>, Vec<Status>) {
    match zeabur_modules::generic_status(object) {
        Ok(status) => {
            let explained = readiness::generic(&object.metadata, &status);
            let failed = (explained.readiness.status == readiness::Status::Failed)
                .then_some(explained.cause)
                .flatten();
            (
                Some(explained.readiness),
                failed.map(|c| c.condition.to_owned()),
                Vec::new(),
            )
        }
        Err(unread) => (
            None,
            None,
            vec![Status::invalid_field(
                &reference.api_version(),
                &reference.kind,
                object.metadata.name.as_deref().unwrap_or_default(),
                "",
                &unread.error,
            )],
        ),
    }
}

const fn segment(group: &str) -> &str {
    if group.is_empty() { CORE } else { group }
}

fn object_id(project: &str, resource: &ResourceRef, name: &str) -> String {
    zeabur_model::id::object(
        project,
        &resource.group,
        &resource.version,
        &resource.resource,
        name,
    )
}

/// Whether a served resource belongs in a project's objects.
fn listed(served: &ServedResource) -> bool {
    served.namespaced
        && served.listable()
        && served.group != "metrics.k8s.io"
        && !(served.group.is_empty() && served.resource == "events")
}

fn summary(project: &str, resource: &ResourceRef, metadata: ObjectMeta) -> ObjectSummary {
    let owner_kind = zeabur_graph::controller_of(&metadata).map(|o| o.kind.clone());
    let name = metadata.name.unwrap_or_default();
    ObjectSummary {
        id: object_id(project, resource, &name),
        owner_kind,
        created_at: metadata.creation_timestamp.map(|t| t.0),
        name,
    }
}

fn unreadable(
    error: ClusterError,
    resource: &ResourceRef,
    project: &str,
) -> Result<Status, ApiError> {
    error
        .into_unreadable(resource.listed_in(Some(project)))
        .map(Into::into)
        .map_err(|other| ApiError::from(other.into_problem("the project's objects")))
}

fn key(group: &str, resource: &str) -> String {
    format!("{}/{resource}", segment(group))
}

/// Reads `?kinds=`, `?all=` and `?label=`.
fn parse_query(query: Option<&str>) -> Result<ListQuery, ApiError> {
    let mut kinds = BTreeSet::new();
    let mut all = false;
    let mut label = None;
    for (name, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        match name.as_ref() {
            "kinds" => kinds.extend(
                value
                    .split(',')
                    .map(str::trim)
                    .filter(|k| !k.is_empty())
                    .map(str::to_owned),
            ),
            "all" => {
                all = match value.as_ref() {
                    "true" => true,
                    "false" => false,
                    other => {
                        return Err(ApiError::from(Problem::new(
                            Kind::BadRequest,
                            format!("`all` must be `true` or `false`, not {other:?}."),
                        )));
                    }
                };
            }
            "label" => {
                let (key, value) = value
                    .split_once('=')
                    .filter(|(k, _)| !k.trim().is_empty())
                    .ok_or_else(|| {
                        ApiError::from(Problem::new(
                            Kind::BadRequest,
                            format!("`label` must be `<key>=<value>`, not {value:?}."),
                        ))
                    })?;
                label = Some((key.trim().to_owned(), value.trim().to_owned()));
            }
            _ => {}
        }
    }
    Ok(ListQuery { kinds, all, label })
}

/// Every listable namespaced kind of a project, kinds first: the usual kinds (or only those named
/// in `kinds`) and, with `all`, every kind that controllers do not generate are read (names, ages
/// and owners only); the rest come back unread. Kinds refused when read are named in
/// `unreadable`. With `label`, only the objects with that label.
#[utoipa::path(get, path = "/api/v1/projects/{project}/objects", tag = "resources", operation_id = "listObjects",
    params(("project" = crate::rules::ProjectName, Path), ObjectListParams),
    responses((status = 200, body = ObjectList), Problems<400>,
              Problems<403>))]
pub(crate) async fn list(
    Person(cluster): Person,
    Path(project): Path<String>,
    RawQuery(query): RawQuery,
) -> Result<Json<ObjectList>, ApiError> {
    let query = parse_query(query.as_deref())?;
    let (requested, all) = (&query.kinds, query.all);
    let served = cluster
        .served_resources()
        .await
        .map_err(|e| ApiError::from(e.into_problem("the cluster's APIs")))?;
    let mut kinds: Vec<(ObjectKind, ResourceRef)> = served
        .iter()
        .filter(|s| listed(s))
        .map(|s| {
            let pair = (s.group.as_str(), s.resource.as_str());
            let reference = s.as_ref();
            let kind = ObjectKind {
                group: s.group.clone(),
                version: s.version.clone(),
                resource: s.resource.clone(),
                kind: s.kind.clone(),
                generated: GENERATED.contains(&pair),
                curated: CURATED.contains(&pair),
                access: AccessReview::default(),
                listed: false,
                items: Vec::new(),
            };
            (kind, reference)
        })
        .collect();
    let wanted = |kind: &ObjectKind| {
        !kind.access.is_denied()
            && ((kind.curated && requested.is_empty())
                || requested.contains(&key(&kind.group, &kind.resource))
                || (all && !kind.generated))
    };
    let to_read: Vec<(usize, ResourceRef)> = kinds
        .iter()
        .enumerate()
        .filter(|(_, (kind, _))| wanted(kind))
        .map(|(i, (_, reference))| (i, reference.clone()))
        .collect();
    let cluster = cluster.as_ref();
    let project_ref = project.as_str();
    let reads: Vec<_> = futures_util::stream::iter(to_read)
        .map(|(i, resource)| async move {
            let read = cluster.list_served_metadata(&resource, project_ref).await;
            (i, resource, read)
        })
        .buffered(CONCURRENCY)
        .collect()
        .await;
    let tried = reads.len();
    let mut refused = Vec::new();
    for (i, resource, read) in reads {
        let Some((kind, _)) = kinds.get_mut(i) else {
            continue;
        };
        match read {
            Ok(Some(metadata)) => {
                let mut objects: Vec<ObjectSummary> = metadata
                    .into_iter()
                    .filter(|m| query.keeps(m))
                    .map(|m| summary(&project, &resource, m))
                    .collect();
                objects.sort_by(|a, b| a.name.cmp(&b.name));
                kind.items = objects;
                kind.listed = true;
                kind.access = AccessReview::allowed();
            }
            Ok(None) => kind.listed = true,
            Err(error) => {
                refused.push(unreadable(error, &resource, &project)?);
                kind.access = AccessReview::denied();
            }
        }
    }
    // Every usual kind refused, and the rules review grants no list: the project itself is out of
    // reach, not a few kinds. Kinds asked for by name are answered one by one in `unreadable`.
    if requested.is_empty()
        && tried > 0
        && refused.len() == tried
        && lists_nothing(cluster, &project).await
    {
        return Err(ApiError::from(Problem {
            kubernetes: refused.into_iter().next(),
            ..Problem::new(
                Kind::Forbidden,
                format!("You do not have permission to list anything in project {project}."),
            )
        }));
    }
    kinds.sort_by(|(a, _), (b, _)| (&a.group, &a.kind).cmp(&(&b.group, &b.kind)));
    Ok(Json(ObjectList {
        id: format!("projects/{project}/objects"),
        items: kinds.into_iter().map(|(k, _)| k).collect(),
        scanned: all,
        errors: refused,
    }))
}

/// Whether the rules review says the person may list nothing in `project`. A failed or incomplete
/// review says nothing, so the kinds' own refusals are answered instead.
async fn lists_nothing(cluster: &dyn Cluster, project: &str) -> bool {
    cluster
        .access_rules(project)
        .await
        .ok()
        .and_then(|rules| rules.lists_any())
        == Some(false)
}

fn not_found(project: &str, what: &str) -> ApiError {
    ApiError::from(Problem::new(
        Kind::NotFound,
        format!("Project {project} has no {what}, or you cannot see it."),
    ))
}

/// One object of a project as YAML, without the server's bookkeeping; any namespaced kind the
/// cluster serves (`core` names the empty group). A Secret comes with its values, read with the
/// person's own credential.
#[utoipa::path(get, path = "/api/v1/projects/{project}/objects/{group}/{version}/{resource}/{name}", tag = "resources", operation_id = "getObject",
    params(("project" = crate::rules::ProjectName, Path),
           ("group" = String, Path, description = "The API group; `core` for the core group"),
           ("version" = String, Path),
           ("resource" = String, Path, description = "The plural resource name, such as `deployments`, or the kind, such as `Deployment`"),
           ("name" = String, Path)),
    responses((status = 200, body = ObjectDocument), Problems<403>,
               Problems<404>, Problems<409>))]
#[expect(
    clippy::disallowed_methods,
    reason = "an object of any kind shown as YAML"
)]
pub(crate) async fn get(
    Person(cluster): Person,
    Path((project, group, version, resource, name)): Path<(String, String, String, String, String)>,
) -> Result<Json<ObjectDocument>, ApiError> {
    let group = if group == CORE { String::new() } else { group };
    let served = cluster
        .served_resources()
        .await
        .map_err(|e| ApiError::from(e.into_problem("the cluster's APIs")))?;
    let Some(found) = served.iter().find(|s| {
        s.group == group && (s.resource == resource || s.kind == resource) && s.namespaced
    }) else {
        return Err(not_found(&project, &format!("{resource} named {name}")));
    };
    let resource = found.resource.clone();
    let what = format!("{resource} named {name}");
    // Discovery names one version of each kind; a link may name another that the cluster serves.
    let reference = ResourceRef::new(&group, &version, &resource, &found.kind);
    let (object, (can_edit, can_delete)) = futures_util::join!(
        cluster.get_object(&reference, Some(&project), &name),
        may_change(cluster.as_ref(), &reference, &project, &name),
    );
    let object = match object {
        Ok(Some(object)) => object,
        Ok(None) => return Err(not_found(&project, &what)),
        Err(error) if error.code() == Some(404) => return Err(not_found(&project, &what)),
        Err(error) => {
            return Err(read_problem(
                error,
                &what,
                get_read(&group, &resource, Some(&project), &name),
            ));
        }
    };
    let provenance = zeabur_graph::provenance(&object.metadata);
    let mut value = serde_json::to_value(&object)
        .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e.to_string())))?;
    if let Some(top) = value.as_object_mut() {
        top.insert("apiVersion".to_owned(), reference.api_version().into());
        top.insert("kind".to_owned(), reference.kind.clone().into());
    }
    let is_secret = reference.is_secret();
    let secret_data = if is_secret {
        let values = cluster
            .reveal_versioned_secret(&project, &name)
            .await
            .map_err(|error| {
                if error.is_not_found() {
                    not_found(&project, &what)
                } else {
                    read_problem(error, &what, get_read("", "secrets", Some(&project), &name))
                }
            })?;
        if values.resource_version != object.metadata.resource_version {
            return Err(Problem::new(
                Kind::Conflict,
                "The secret changed while it was being read. Open it again.",
            )
            .into());
        }
        show_data(&mut value, &values.values)
    } else {
        None
    };
    let yaml = zeabur_graph::manifest::to_yaml(&value)
        .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e)))?;
    let status = if is_secret {
        None
    } else {
        value
            .get("status")
            .filter(|s| !s.is_null() && s.as_object().is_none_or(|m| !m.is_empty()))
            .cloned()
    };
    let (readiness, failed_condition, errors) = if status.is_some() {
        explain(&object, &reference)
    } else {
        (None, None, Vec::new())
    };
    Ok(Json(ObjectDocument {
        id: object_id(&project, &reference, &name),
        resource: reference.resource.clone(),
        yaml,
        status,
        readiness,
        failed_condition,
        secret_data,
        origin: ObjectReference {
            uid: object.metadata.uid.clone(),
            resource_version: object.metadata.resource_version.clone(),
            ..ObjectReference::complete(
                &reference.api_version(),
                &reference.kind,
                Some(&project),
                &name,
            )
        },
        provenance,
        can_edit,
        can_delete,
        errors,
    }))
}

/// Puts a Secret's `values` in its `data`, in base64, in place of `data` and `stringData`; the
/// same map, or `None` when `secret` is not an object.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "an object of any kind shown as YAML"
)]
fn show_data(
    secret: &mut serde_json::Value,
    values: &BTreeMap<String, Vec<u8>>,
) -> Option<BTreeMap<String, String>> {
    let top = secret.as_object_mut()?;
    top.remove("stringData");
    top.remove("data");
    let data: BTreeMap<String, String> = values
        .iter()
        .map(|(key, bytes)| (key.clone(), STANDARD.encode(bytes)))
        .collect();
    if !data.is_empty() {
        top.insert("data".to_owned(), json!(data));
    }
    Some(data)
}

/// Whether the person may patch and delete the object, one `SelfSubjectAccessReview` each.
async fn may_change(
    cluster: &dyn Cluster,
    resource: &ResourceRef,
    project: &str,
    name: &str,
) -> (AccessReview, AccessReview) {
    let review = |verb: &str| {
        Denied::new(
            verb,
            &resource.group,
            &resource.resource,
            Some(project),
            Some(name),
        )
    };
    let (edit, delete) = (review("patch"), review("delete"));
    let (edit, delete) =
        futures_util::join!(cluster.review_access(&edit), cluster.review_access(&delete));
    (edit.into(), delete.into())
}
