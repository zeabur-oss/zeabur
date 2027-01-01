//! The `template` and `pageServer` changes: a template of Zeabur Catalog, rendered for the project
//! ([`zeabur_catalog::Catalog`]) and opened into the `create` of each object.
//!
//! A `pageServer` change is the `error-pages` template with the project's HTML in its ConfigMap of
//! pages. A review renders each template once ([`render_all`]) and its objects stay objects; the
//! plan checks their kinds with discovery and sends every write as a dry run first.

mod database;
mod mariadb;
mod mongodb;
pub(crate) mod object_storage;

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::State;
use serde::{Deserialize, Serialize};
#[expect(
    clippy::disallowed_types,
    reason = "templates render objects of any kind"
)]
use serde_json::Value;
use serde_json::json;
use utoipa::ToSchema;
use zeabur_catalog::templates::{
    CLUSTER_ISSUER_INPUT, DOMAIN_INPUT, INPUTS_ANNOTATION, INSTANCE_LABEL, REVISION_ANNOTATION,
    SignIn, TEMPLATE_LABEL, annotate, main_workload, sign_in,
};
use zeabur_catalog::{Catalog, Encoding, RenderError, RenderOptions, Rendered, Template};
use zeabur_core::problem::{Kind, Problem, ProblemAt};
use zeabur_graph::fields::{Fields, FieldsError, Step};
use zeabur_graph::manifest::read_options;
use zeabur_kube::k8s_openapi::api::core::v1::{ConfigMap, Secret};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::{ManagedFieldsEntry, ObjectMeta};
use zeabur_model::kernel::names::ANNOTATION_DISPLAY_NAME;
use zeabur_model::{WorkloadRef, pod_template_path};
use zeabur_plan::{
    Change, ErrorPageHtml, PlanRequest, Random, RandomEncoding, TemplateChange, Warning,
    checked_display_name,
};

use crate::error::{ApiError, Problems, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// The template a `pageServer` change deploys.
pub(crate) const PAGE_SERVER_TEMPLATE: &str = "error-pages";

/// A request with its templates opened.
#[derive(Debug)]
pub(crate) struct Opened {
    pub(crate) request: PlanRequest,
    /// Sparse applies of the fields the person set, by rendered object.
    #[expect(clippy::disallowed_types, reason = "arbitrary rendered objects")]
    pub(crate) ownership: BTreeMap<String, Value>,
    /// Each template that runs on some architectures only.
    pub(crate) placements: Vec<Placement>,
    /// What an `upgradeTemplate` change applies.
    pub(crate) upgrade: Option<Render>,
}

/// What the template of one change renders.
#[derive(Debug)]
pub(crate) struct Render {
    pub(crate) rendered: Rendered,
    /// The annotations of the install, on each object and each generated Secret.
    pub(crate) annotations: BTreeMap<String, String>,
    /// The template's id.
    template: String,
    /// The architectures it lists.
    architectures: Vec<String>,
}

/// The renders of a request, by the index of the change.
pub(crate) type Renders = BTreeMap<usize, Render>;

/// The architectures a template runs on, and whether its pods select them.
#[derive(Debug)]
pub(crate) struct Placement {
    /// The template's id.
    pub(crate) template: String,
    /// The architectures it lists, as the node label `kubernetes.io/arch` names them.
    pub(crate) architectures: Vec<String>,
    /// Every pod spec of its objects selects nodes by `kubernetes.io/arch`.
    pub(crate) selected: bool,
}

/// Refuses the templates of `placements` that no node of `nodes` runs, and gives a warning for
/// each that only some nodes run. Nodes that are not known pass.
///
/// # Errors
///
/// `422` for a template that no node runs.
pub(crate) fn place(
    placements: &[Placement],
    nodes: &BTreeSet<String>,
) -> Result<Vec<Warning>, ApiError> {
    let mut warnings = Vec::new();
    for placement in placements {
        let listed = placement.architectures.iter().map(String::as_str);
        let others = zeabur_catalog_engine::install::other_architectures(listed, nodes);
        if others.is_empty() {
            continue;
        }
        if others.len() == nodes.len() {
            return Err(ApiError::from(Problem::new(
                Kind::Invalid,
                format!(
                    "Template {} runs on {} nodes only, and this cluster has none: its nodes are \
                     {}.",
                    placement.template,
                    placement.architectures.join(", "),
                    others.join(", ")
                ),
            )));
        }
        warnings.push(Warning::SomeNodes {
            template: placement.template.clone(),
            others,
            selected: placement.selected,
        });
    }
    Ok(warnings)
}

/// `renders` with the template of each other change of `request` that has one.
///
/// # Errors
///
/// `409` when a form was built from another revision of its template; `422` when a template's
/// domain or inputs fail the catalogue's checks, or the template needs a `ClusterIssuer` and
/// Zeabur has none; `404` for a template Zeabur does not offer; `500` when a template it offers
/// does not render.
pub(crate) fn render_all(
    catalog: &Catalog,
    namespace: &str,
    cluster_issuer: Option<&str>,
    request: &PlanRequest,
    mut renders: Renders,
) -> Result<Renders, ApiError> {
    for (index, change) in request.changes.iter().enumerate() {
        if renders.contains_key(&index) {
            continue;
        }
        let (id, revision, domain, inputs) = if let Change::Template(form) = change {
            (&form.template, &form.revision, &form.domain, &form.inputs)
        } else if let Change::UpgradeTemplate(form) = change {
            (&form.template, &form.revision, &form.domain, &form.inputs)
        } else if let Change::PageServer(pages) = change {
            let render = page_server(catalog, namespace, cluster_issuer, pages)
                .map_err(|e| problem(&e, index, PAGE_SERVER_TEMPLATE))?;
            renders.insert(index, render);
            continue;
        } else {
            continue;
        };
        let template = catalog.template(id).map_err(|e| problem(&e, index, id))?;
        if &template.revision != revision {
            return Err(at(
                index,
                Problem::new(
                    Kind::Conflict,
                    "A template changed after the form was loaded. Reload and deploy it again.",
                ),
            ));
        }
        let domain = domain.as_deref();
        let render = render(
            catalog,
            &template,
            namespace,
            cluster_issuer,
            domain,
            inputs,
            index,
        )?;
        renders.insert(index, render);
    }
    Ok(renders)
}

/// The page server with the project's `pages`.
fn page_server(
    catalog: &Catalog,
    namespace: &str,
    cluster_issuer: Option<&str>,
    pages: &ErrorPageHtml,
) -> Result<Render, RenderError> {
    let template = catalog.template(PAGE_SERVER_TEMPLATE)?;
    let inputs = given(&template, cluster_issuer, None, &BTreeMap::new());
    let options = RenderOptions {
        namespace,
        inputs: &inputs,
    };
    let mut rendered = catalog.render(&template, &options)?;
    for object in &mut rendered.objects {
        write_pages(object, pages);
    }
    Ok(Render {
        rendered,
        annotations: BTreeMap::new(),
        template: template.id,
        architectures: template.architectures,
    })
}

/// `request` with each `template` and `pageServer` change opened into the `create` of each object
/// of its render.
///
/// # Errors
///
/// `422` when a person's edit does not fit the render, or names no service.
pub(crate) fn open(
    namespace: &str,
    request: PlanRequest,
    mut renders: Renders,
) -> Result<Opened, ApiError> {
    let mut changes = Vec::with_capacity(request.changes.len());
    let mut placements = Vec::new();
    let mut ownership = BTreeMap::new();
    let mut upgrade = None;
    for (index, change) in request.changes.into_iter().enumerate() {
        let Some(mut render) = renders.remove(&index) else {
            changes.push(change);
            continue;
        };
        if let Change::Template(template) = &change {
            changes.extend(generated_secrets(&render)?);
            let objects = &mut render.rendered.objects;
            // A recorded release has the edits in its objects already.
            if !template.record_release {
                edit(
                    objects,
                    template.edits.clone(),
                    index,
                    namespace,
                    &mut ownership,
                )?;
            }
            claim_name(objects, template, namespace, &mut ownership)
                .map_err(|problem| at(index, *problem))?;
        }
        if !render.architectures.is_empty() {
            placements.push(Placement {
                template: std::mem::take(&mut render.template),
                architectures: std::mem::take(&mut render.architectures),
                selected: zeabur_catalog_engine::install::selects_architecture(&Value::Array(
                    render.rendered.objects.clone(),
                )),
            });
        }
        if matches!(change, Change::UpgradeTemplate(_)) {
            changes.push(change);
            upgrade = Some(render);
        } else {
            changes.extend(render.rendered.objects.into_iter().map(Change::create));
        }
    }
    Ok(Opened {
        request: PlanRequest { changes },
        ownership,
        placements,
        upgrade,
    })
}

/// Adds the name `template` gives the install's main workload to the fields Zeabur owns.
#[expect(
    clippy::disallowed_types,
    reason = "a sparse apply of a rendered object"
)]
fn claim_name(
    objects: &[Value],
    template: &TemplateChange,
    namespace: &str,
    ownership: &mut BTreeMap<String, Value>,
) -> Result<(), Box<Problem>> {
    let name = checked_display_name(template.display_name.as_deref())
        .map_err(|e| super::writes::plan_problem(e).0)?;
    let Some(name) = name else { return Ok(()) };
    let id = &template.template;
    let main = main_workload(objects, id).ok_or_else(|| {
        Box::new(Problem::new(
            Kind::Invalid,
            format!("Template {id} has no service of its own to name."),
        ))
    })?;
    let body = json!({
        "apiVersion": main.kind.api_version(),
        "kind": main.kind.as_str(),
        "metadata": {"name": main.name, "namespace": namespace},
    });
    let claim = ownership.entry(object_key(&body)).or_insert(body);
    let annotations = BTreeMap::from([(ANNOTATION_DISPLAY_NAME.to_owned(), name.to_owned())]);
    annotate(claim, &annotations);
    Ok(())
}

/// A create of a Secret for each name the generated inputs of `render` share, with the install's
/// labels and annotations. The apply makes the values.
fn generated_secrets(render: &Render) -> Result<Vec<Change>, ApiError> {
    let Render {
        rendered,
        annotations,
        ..
    } = render;
    rendered
        .secrets
        .iter()
        .map(|(name, keys)| {
            let secret = Secret {
                metadata: ObjectMeta {
                    name: Some(name.clone()),
                    labels: Some(rendered.labels.clone()),
                    annotations: Some(annotations.clone()),
                    ..ObjectMeta::default()
                },
                type_: Some("Opaque".to_owned()),
                ..Secret::default()
            };
            let object = serde_json::to_value(&secret).map_err(|e| {
                ApiError::from(Problem::new(
                    Kind::Internal,
                    format!("Zeabur could not write a generated Secret: {e}"),
                ))
            })?;
            let generate = keys
                .iter()
                .map(|(key, how)| {
                    let encoding = match how.encoding {
                        Encoding::Base64url => RandomEncoding::Base64url,
                        Encoding::Hex => RandomEncoding::Hex,
                    };
                    let random = Random {
                        bytes: how.bytes,
                        encoding,
                    };
                    (key.clone(), random)
                })
                .collect();
            Ok(Change::Create {
                object,
                yaml: None,
                generate,
                copy_from: None,
            })
        })
        .collect()
}

/// The change that deploys `template` as it is now, with `inputs`.
pub(super) fn template_change(template: &Template, inputs: BTreeMap<String, String>) -> Change {
    Change::Template(TemplateChange {
        record_release: false,
        edits: BTreeMap::new(),
        template: template.id.clone(),
        revision: template.revision.clone(),
        domain: None,
        inputs,
        display_name: None,
    })
}

pub(super) fn at(change: usize, problem: Problem) -> ApiError {
    ApiError::from(Problem {
        at: Some(ProblemAt {
            change,
            line: None,
            field: None,
        }),
        ..problem
    })
}

/// What `template` renders for [`given`] inputs, each object with the install's annotations.
pub(crate) fn render(
    catalog: &Catalog,
    template: &Template,
    namespace: &str,
    cluster_issuer: Option<&str>,
    domain: Option<&str>,
    inputs: &BTreeMap<String, String>,
    index: usize,
) -> Result<Render, ApiError> {
    let mut inputs = given(template, cluster_issuer, domain, inputs);
    let annotations = template.annotations(&inputs);
    let database = database::Options::take(&template.id, &mut inputs);
    let store = object_storage::Options::take(&template.id, &mut inputs);
    let mut rendered = catalog
        .render(
            template,
            &RenderOptions {
                namespace,
                inputs: &inputs,
            },
        )
        .map_err(|e| problem(&e, index, &template.id))?;
    let invalid = |detail| at(index, Problem::new(Kind::Invalid, detail));
    if let Some(database) = database {
        database.configure(&mut rendered).map_err(invalid)?;
    }
    if let Some(store) = store {
        store.configure(&mut rendered).map_err(invalid)?;
    }
    for object in &mut rendered.objects {
        annotate(object, &annotations);
    }
    Ok(Render {
        rendered,
        annotations,
        template: template.id.clone(),
        architectures: template.architectures.clone(),
    })
}

/// `inputs` with `domain` and Zeabur's `cluster_issuer` as the inputs of those names, when
/// `template` has them.
fn given(
    template: &Template,
    cluster_issuer: Option<&str>,
    domain: Option<&str>,
    inputs: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut inputs = inputs.clone();
    for (needs, name, value) in [
        (template.needs_domain, DOMAIN_INPUT, domain),
        (
            template.needs_cluster_issuer,
            CLUSTER_ISSUER_INPUT,
            cluster_issuer,
        ),
    ] {
        if let (true, Some(value)) = (needs, value) {
            inputs.insert(name.to_owned(), value.to_owned());
        }
    }
    inputs
}

pub(crate) fn problem(error: &RenderError, change: usize, template: &str) -> ApiError {
    let kind = match error {
        RenderError::UnknownTemplate(_) => Kind::NotFound,
        RenderError::Broken { .. } => Kind::Internal,
        RenderError::Namespace(_)
        | RenderError::NoDomain
        | RenderError::NoClusterIssuer
        | RenderError::Generated(_)
        | RenderError::Missing(_)
        | RenderError::Invalid { .. }
        | RenderError::UnknownInput(_) => Kind::Invalid,
    };
    // The form has its own field for the domain, and the issuer is a setting.
    let field = match error.input() {
        Some(DOMAIN_INPUT) => Some("domain".to_owned()),
        Some(CLUSTER_ISSUER_INPUT) | None => None,
        Some(name) => Some(format!("inputs.{name}")),
    };
    let detail = if matches!(error, RenderError::Broken { .. }) {
        format!("{error} ({template})")
    } else {
        error.to_string()
    };
    ApiError::from(Problem {
        at: Some(ProblemAt {
            change,
            line: None,
            field,
        }),
        ..Problem::new(kind, detail)
    })
}

/// The templates of Zeabur Catalog deployed in a project.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeployedTemplates {
    /// By template id, then by instance.
    pub items: Vec<DeployedTemplate>,
}

/// A template deployed in a project, with what its install was given: the form of its upgrade
/// starts with these values.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeployedTemplate {
    /// Revision on the workload, preferring the template's main workload.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workload_revision: Option<u32>,
    /// Active revision in the release index, used for upgrades and restores.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_revision: Option<u32>,
    /// The release records cannot be read, so the template cannot be upgraded here.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub release_unreadable: bool,
    /// Older revisions that can be restored.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub release_history: Vec<u32>,
    /// The template's id (`miniflux`).
    pub template: String,
    /// Its `app.kubernetes.io/instance` label: the input `name` when it was given, and the
    /// template's id otherwise.
    pub instance: String,
    /// The template's `revision` it was rendered from; absent for an install that does not
    /// record it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// The domain it was given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// The other inputs it was given that are not generated, by name.
    pub inputs: BTreeMap<String, String>,
    /// Its main service, whose page a person opens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main: Option<WorkloadRef>,
    /// The account its template made at the first start.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sign_in: Option<SignIn>,
}

pub(crate) mod removals;

#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "verify stable installation identity across catalog versions"
)]
pub(super) fn same_install(a: &Value, b: &Value) -> bool {
    [
        "/apiVersion",
        "/kind",
        "/metadata/name",
        "/metadata/namespace",
        "/metadata/labels/templates.zeabur.com~1template",
        "/metadata/labels/app.kubernetes.io~1instance",
    ]
    .iter()
    .all(|p| a.pointer(p) == b.pointer(p))
}

#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "compare protected paths in arbitrary rendered objects"
)]
pub(super) fn same_identity(object: &Value, edited: &Value) -> bool {
    [
        "/apiVersion",
        "/metadata/annotations/templates.zeabur.com~1release",
        "/metadata/annotations/templates.zeabur.com~1release-digest",
        "/metadata/annotations/templates.zeabur.com~1removed-fields",
        "/kind",
        "/metadata/name",
        "/metadata/namespace",
        "/metadata/labels/templates.zeabur.com~1template",
        "/metadata/labels/app.kubernetes.io~1instance",
        "/metadata/annotations/templates.zeabur.com~1inputs",
        "/metadata/annotations/templates.zeabur.com~1revision",
    ]
    .iter()
    .all(|path| object.pointer(path) == edited.pointer(path))
}

use zeabur_release::compose;

#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    clippy::indexing_slicing,
    reason = "rendered objects of arbitrary kinds, with identity checked before copying it"
)]
fn edit(
    objects: &mut [Value],
    mut edits: BTreeMap<String, String>,
    index: usize,
    namespace: &str,
    ownership: &mut BTreeMap<String, Value>,
) -> Result<(), ApiError> {
    for object in objects {
        let key = object_key(object);
        if let Some(yaml) = edits.remove(&key) {
            let invalid = |message: String| {
                at(
                    index,
                    Problem::new(Kind::Invalid, format!("{key}: {message}")),
                )
            };
            let input: Value = serde_saphyr::from_str_with_options(&yaml, read_options())
                .map_err(|e| invalid(e.to_string()))?;
            let (comparison, mut edited) = compose(object, input).map_err(invalid)?;
            if !same_identity(object, &edited) {
                return Err(invalid(
                    "Keep the object's identity and template metadata.".to_owned(),
                ));
            }
            if let Some(mut fields) = changed(&comparison, &edited) {
                let root = fields
                    .as_object_mut()
                    .ok_or_else(|| invalid("Expected an object.".to_owned()))?;
                for field in ["apiVersion", "kind"] {
                    root.insert(field.to_owned(), edited[field].clone());
                }
                let metadata = root
                    .entry("metadata")
                    .or_insert_with(|| Value::Object(serde_json::Map::new()))
                    .as_object_mut()
                    .ok_or_else(|| invalid("Expected metadata.".to_owned()))?;
                metadata.insert("name".to_owned(), edited["metadata"]["name"].clone());
                metadata.insert("namespace".to_owned(), Value::String(namespace.to_owned()));
                ownership.insert(key.clone(), fields);
            }
            removals::record(object, &mut edited).map_err(|e| invalid(e.to_string()))?;
            *object = edited;
        }
    }
    if let Some(key) = edits.keys().next() {
        return Err(at(
            index,
            Problem::new(
                Kind::Invalid,
                format!("The template no longer renders {key}."),
            ),
        ));
    }
    Ok(())
}

/// The rendered objects before admission, without generated Secret values.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct TemplatePreview {
    /// YAML by apiVersion/kind/name.
    objects: BTreeMap<String, String>,
}

#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "a template renders any kind"
)]
pub(crate) fn object_key(object: &Value) -> String {
    format!(
        "{}/{}/{}",
        object["apiVersion"].as_str().unwrap_or_default(),
        object["kind"].as_str().unwrap_or_default(),
        object
            .get("metadata")
            .and_then(|m| m.get("name"))
            .and_then(Value::as_str)
            .unwrap_or_default()
    )
}

/// Claim only fields a person supplied. Only known [PodSpec] paths merge containers and their
/// variables by name.
/// [Server-side apply] treats unannotated CRD lists (including MOCO's containers)
/// as atomic, so a shared claim must match the entire list applied by the catalog.
///
/// [PodSpec]: https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/pod-v1/#containers
/// [Server-side apply]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#merge-strategy
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "an apply configuration for any template object"
)]
fn changed(base: &Value, edited: &Value) -> Option<Value> {
    /// The path of a container's variables from the container itself.
    const CONTAINER: &[&str] = &["env"];

    fn diff(base: &Value, edited: &Value, pod_path: Option<&[&str]>) -> Option<Value> {
        if base == edited {
            return None;
        }
        if let Some(map) = edited.as_object() {
            let mut result = serde_json::Map::new();
            for (key, value) in map {
                // The removal annotation preserves cleared fields across upgrades.
                // A second apply cannot share ownership of an absent value.
                if value.is_null() {
                    continue;
                }
                let old = &base[key];
                let named = match pod_path {
                    Some([]) => matches!(key.as_str(), "containers" | "initContainers"),
                    Some(path) => path == CONTAINER && key == "env",
                    None => false,
                };
                if named
                    && value.as_array().is_some_and(|items| {
                        items
                            .iter()
                            .all(|item| item.get("name").is_some_and(Value::is_string))
                    })
                    && old.is_array()
                {
                    let mut entries = Vec::new();
                    for item in value.as_array()? {
                        let previous = old
                            .as_array()?
                            .iter()
                            .find(|v| v["name"] == item["name"])
                            .unwrap_or(&Value::Null);
                        let item_path = (key != "env").then_some(CONTAINER);
                        if let Some(mut fields) = diff(previous, item, item_path) {
                            fields
                                .as_object_mut()?
                                .insert("name".to_owned(), item.get("name")?.clone());
                            entries.push(fields);
                        }
                    }
                    if !entries.is_empty() {
                        result.insert(key.clone(), Value::Array(entries));
                    }
                } else {
                    let child = pod_path.and_then(|path| path.strip_prefix(&[key.as_str()]));
                    if let Some(fields) = diff(old, value, child) {
                        result.insert(key.clone(), fields);
                    }
                }
            }
            return (!result.is_empty()).then_some(Value::Object(result));
        }
        Some(edited.clone())
    }

    let api_version = edited["apiVersion"].as_str().unwrap_or_default();
    let kind = edited["kind"].as_str().unwrap_or_default();
    let pod_path = if (api_version, kind) == ("v1", "Pod") {
        Some(vec!["spec"])
    } else {
        pod_template_path(api_version, kind).map(|path| [path, &["spec"]].concat())
    };
    diff(base, edited, pod_path.as_deref())
}

/// A map owned as a single [FieldsV1] leaf must match the complete catalog value.
/// Follow the catalog create dry run's field set, using only submitted values for
/// the claim so it cannot pick up defaults or fields injected by webhooks.
///
/// [FieldsV1]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "inspect the field set of an arbitrary rendered Kubernetes object"
)]
pub(crate) fn complete_atomic_maps(
    claim: &mut Value,
    body: &Value,
    answer: &Value,
) -> Result<(), FieldsError> {
    fn expand(claim: &mut Value, body: &Value, fields: &Fields) {
        if let Some(map) = claim.as_object_mut() {
            for (key, partial) in map {
                let Some(child) = fields.get(&Step::field(key)) else {
                    continue;
                };
                let Some(full) = body.get(key) else { continue };
                if full.is_object() && child.is_leaf() {
                    partial.clone_from(full);
                } else {
                    expand(partial, full, child);
                }
            }
        } else if let (Some(items), Some(full)) = (claim.as_array_mut(), body.as_array()) {
            // Only PodSpec containers and their variables have sparse list claims. Never match by
            // index.
            for item in items {
                let Some(name) = item.get("name").and_then(Value::as_str) else {
                    continue;
                };
                if let Some(child) = fields.get(&Step::named(name))
                    && let Some(original) = full.iter().find(|v| v.get("name") == item.get("name"))
                {
                    expand(item, original, child);
                }
            }
        }
    }

    let entries: Vec<ManagedFieldsEntry> = answer
        .pointer("/metadata/managedFields")
        .map(Vec::<ManagedFieldsEntry>::deserialize)
        .transpose()
        .map_err(|e| FieldsError {
            token: e.to_string(),
        })?
        .unwrap_or_default();
    for entry in &entries {
        if entry.manager.as_deref() == Some(zeabur_plan::FieldManager::Catalog.name()) {
            expand(claim, body, &Fields::of(entry)?);
        }
    }
    Ok(())
}

/// Render a deploy form before the person edits it. No object is written.
#[utoipa::path(post, path = "/api/v1/projects/{project}/templates/preview", tag = "projects",
    operation_id = "previewTemplate",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    request_body = zeabur_plan::TemplateChange,
    responses((status = 200, body = TemplatePreview), Problems<404>, Problems<409>, Problems<422>, Problems<503>))]
pub(crate) async fn preview(
    State(state): State<AppState>,
    Person(_cluster): Person,
    Path(project): Path<String>,
    Json(change): Json<TemplateChange>,
) -> Result<Json<TemplatePreview>, ApiError> {
    let (_, current) = crate::cluster::catalog::read(&state).await?;
    let catalog = current.templates;
    let renders = render_all(
        &catalog,
        &project,
        state.settings.domains.cluster_issuer.as_deref(),
        &PlanRequest {
            changes: vec![Change::Template(change)],
        },
        Renders::new(),
    )?;
    let objects = renders
        .values()
        .flat_map(|render| &render.rendered.objects)
        .map(|o| {
            serde_saphyr::to_string(o)
                .map(|text| (object_key(o), text))
                .map_err(|e| ApiError::from(Problem::new(Kind::Internal, e.to_string())))
        })
        .collect::<Result<_, _>>()?;
    Ok(Json(TemplatePreview { objects }))
}

/// The templates deployed in a project, read from their workloads' labels and annotations.
#[utoipa::path(get, path = "/api/v1/projects/{project}/templates", tag = "projects",
    operation_id = "getDeployedTemplates",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = DeployedTemplates), Problems<404>))]
pub(crate) async fn deployed(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<DeployedTemplates>, ApiError> {
    let objects = cluster
        .namespace_workloads(&project)
        .await
        .map_err(|e| read_problem(e, &format!("project {project}"), project_read(&project)))?;
    let (snapshot, _) = super::snapshot(objects, (state.clock)());
    let catalog = crate::cluster::catalog::current(&state).await.templates;
    let mut items = BTreeMap::new();
    for workload in zeabur_graph::workloads(&snapshot) {
        let meta = workload.meta();
        let label = |key: &str| meta.labels.as_ref().and_then(|l| l.get(key));
        let Some(template) = label(TEMPLATE_LABEL) else {
            continue;
        };
        // Databases have their own image-only update plan. Replaying the whole
        // template here could reset storage or run MySQL's setup Job again.
        if matches!(template.as_str(), "mysql" | "mariadb")
            && label(zeabur_model::kernel::names::LABEL_DATABASE).is_some()
        {
            continue;
        }
        let instance = label(INSTANCE_LABEL).unwrap_or(template);
        let annotation = |key: &str| meta.annotations.as_ref().and_then(|a| a.get(key));
        let mut inputs: BTreeMap<String, String> = annotation(INPUTS_ANNOTATION)
            .and_then(|i| serde_json::from_str(i).ok())
            .unwrap_or_default();
        let revision = annotation(super::writes::release_store::REV).and_then(|s| s.parse().ok());
        let item = items
            .entry((template.clone(), instance.clone()))
            .or_insert_with(|| {
                let offered = catalog.template(template).ok();
                DeployedTemplate {
                    sign_in: offered.as_ref().and_then(|t| sign_in(t, &inputs)),
                    main: offered.and_then(|t| t.main),
                    workload_revision: revision,
                    release_revision: None,
                    release_history: Vec::new(),
                    release_unreadable: false,
                    template: template.clone(),
                    instance: instance.clone(),
                    revision: annotation(REVISION_ANNOTATION).cloned(),
                    domain: inputs.remove(DOMAIN_INPUT),
                    inputs,
                }
            });
        if item
            .main
            .as_ref()
            .is_some_and(|main| main.kind == workload.kind() && main.name == workload.name())
        {
            item.workload_revision = revision;
        }
    }
    for item in items
        .values_mut()
        .filter(|item| item.workload_revision.is_some())
    {
        let id = zeabur_release::Identity {
            template: item.template.clone(),
            project: project.clone(),
            instance: item.instance.clone(),
        };
        let Ok(Some((index, _))) =
            super::writes::release_store::current(cluster.as_ref(), &id).await
        else {
            item.release_unreadable = true;
            continue;
        };
        item.release_revision = (index.active > 0).then_some(index.active);
        item.release_history = index
            .history
            .into_keys()
            .filter(|n| *n != index.active && Some(*n) != item.workload_revision)
            .rev()
            .collect();
    }
    Ok(Json(DeployedTemplates {
        items: items.into_values().collect(),
    }))
}

/// Writes `pages` into `object` when it is the page server's ConfigMap of pages. `object` is a
/// rendered document of any kind, so it stays a raw `Value`.
#[expect(
    clippy::disallowed_types,
    reason = "templates render objects of any kind"
)]
fn write_pages(object: &mut Value, pages: &ErrorPageHtml) {
    let html = [
        ("502.html", &pages.bad_gateway),
        ("503.html", &pages.service_unavailable),
        ("504.html", &pages.gateway_timeout),
        ("maintenance.html", &pages.maintenance),
    ];
    let Ok(mut map) = ConfigMap::deserialize(&*object) else {
        return;
    };
    if !zeabur_model::adapters::error_pages::is_page_server(&map.metadata) {
        return;
    }
    map.data.get_or_insert_default().extend(
        html.into_iter()
            .filter_map(|(key, page)| page.as_ref().map(|page| (key.to_owned(), page.clone()))),
    );
    if let Ok(written) = serde_json::to_value(&map) {
        *object = written;
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn untyped_objects_still_claim_edited_fields() {
        let edited = json!({"containers": [{"name": "app", "image": "new"}]});
        assert_eq!(changed(&Value::Null, &edited), Some(edited.clone()));
        let base = json!({"containers": [{"name": "app", "image": "old"}]});
        assert_eq!(changed(&base, &edited), Some(edited));
    }

    #[test]
    fn an_edited_variable_claims_no_other_variable() {
        let object = |env: Value| {
            json!({"apiVersion": "apps/v1", "kind": "Deployment", "spec": {"template": {"spec": {
                "containers": [{"name": "app", "env": env}]}}}})
        };
        let base =
            object(json!([{"name": "DOMAIN", "value": "a.test"}, {"name": "MODE", "value": "x"}]));
        let edited = object(
            json!([{"name": "DOMAIN", "value": "a.test"}, {"name": "MODE", "value": "y"},
            {"name": "ADDED", "value": "1"}]),
        );
        assert_eq!(
            changed(&base, &edited).unwrap()["spec"],
            object(json!([{"name": "MODE", "value": "y"}, {"name": "ADDED", "value": "1"}]))["spec"]
        );
    }

    #[test]
    fn moco_claim_includes_the_whole_atomic_container_list() {
        let base = json!({
            "apiVersion": "moco.cybozu.com/v1beta2", "kind": "MySQLCluster",
            "spec": {"podTemplate": {"spec": {"containers": [
                {"name": "mysqld", "image": "mysql:8", "resources": {"requests": {"cpu": "1"}}},
                {"name": "sidecar", "image": "helper"}
            ]}}}
        });
        let mut edited = base.clone();
        edited["spec"]["podTemplate"]["spec"]["containers"][0]["resources"]["requests"]["cpu"] =
            json!("2");
        assert_eq!(
            changed(&base, &edited),
            Some(json!({"spec": edited["spec"]}))
        );
    }

    #[test]
    fn only_builtin_pod_spec_lists_claim_individual_container_fields() {
        for key in ["containers", "initContainers"] {
            let mut base = json!({
                "apiVersion": "apps/v1", "kind": "Deployment",
                "spec": {"template": {"spec": {(key): [
                    {"name": "app", "image": "old", "args": ["start"]},
                    {"name": "sidecar", "image": "helper"}
                ]}}}
            });
            let mut edited = base.clone();
            edited["spec"]["template"]["spec"][key][0]["image"] = json!("new");
            assert_eq!(
                changed(&base, &edited),
                Some(json!({
                    "spec": {"template": {"spec": {(key): [{"name": "app", "image": "new"}]}}}
                }))
            );

            base["apiVersion"] = json!("example.org/v1");
            edited["apiVersion"] = json!("example.org/v1");
            assert_eq!(
                changed(&base, &edited),
                Some(json!({"spec": edited["spec"]}))
            );
        }
    }

    #[test]
    fn mariadb_claim_uses_the_complete_atomic_reference_but_only_changed_granular_fields() {
        let base = json!({"apiVersion":"k8s.mariadb.com/v1alpha1","kind":"MariaDB","spec":{
            "rootPasswordSecretKeyRef":{"name":"old","key":"password"},
            "storage":{"size":"1Gi","storageClassName":"fast"}
        }});
        let mut body = base.clone();
        body["spec"]["rootPasswordSecretKeyRef"]["name"] = json!("new");
        body["spec"]["storage"]["size"] = json!("2Gi");
        let answer = json!({"metadata":{"managedFields":[
            {"manager":"webhook","fieldsV1":{"f:spec":{"f:storage":{}}}},
            {"manager":"zeabur-catalog","fieldsV1":{"f:spec":{
                "f:rootPasswordSecretKeyRef":{},
                "f:storage":{".":{},"f:size":{},"f:storageClassName":{}}
            }}}
        ]}});
        let mut claim = changed(&base, &body).unwrap();
        complete_atomic_maps(&mut claim, &body, &answer).unwrap();
        assert_eq!(
            claim,
            json!({"spec":{
                "rootPasswordSecretKeyRef":{"name":"new","key":"password"},
                "storage":{"size":"2Gi"}
            }})
        );
    }

    /// An atomic map left partial would be applied as the whole map, so a catalog field set that
    /// does not read is an error, not one that owns nothing.
    #[test]
    fn a_catalog_field_set_that_does_not_read_is_an_error() {
        let body = json!({"spec": {"storage": {"size": "2Gi", "storageClassName": "fast"}}});
        let answer = json!({"metadata": {"managedFields": [{"manager": "zeabur-catalog",
            "fieldsV1": {"f:spec": {"f:storage": {}, "i:first": {}}}}]}});
        let mut claim = json!({"spec": {"storage": {"size": "2Gi"}}});
        let error = complete_atomic_maps(&mut claim, &body, &answer).unwrap_err();
        assert_eq!(error.token, "i:first");
    }

    #[test]
    fn explicit_replace_pins_the_same_scalar_and_test_blocks_a_renamed_container() {
        let base = json!({"spec":{"containers":[{"name":"app","cpu":"1","memory":"1Gi"}]}});
        let patch = json!([
            {"op":"test","path":"/spec/containers/0/name","value":"app"},
            {"op":"replace","path":"/spec/containers/0/cpu","value":"1"}
        ]);
        let (comparison, edited) = compose(&base, patch.clone()).unwrap();
        assert_eq!(edited, base);
        assert!(changed(&comparison, &edited).is_some());
        assert!(
            compose(
                &base,
                json!([{"op":"replace","path":"/spec/containers/0/cpu","value":"2"}])
            )
            .is_err()
        );
        let mut renamed = base;
        renamed["spec"]["containers"][0]["name"] = json!("web");
        assert!(compose(&renamed, patch).is_err());
    }

    /// `request` opened as a plan in `shop` opens it.
    pub(super) fn opened(catalog: &Catalog, request: PlanRequest) -> Result<Opened, ApiError> {
        let issuer = Some("letsencrypt");
        let renders = render_all(catalog, "shop", issuer, &request, Renders::new())?;
        open("shop", request, renders)
    }

    fn fixture() -> Catalog {
        Catalog::new(&zeabur_catalog::api::fixture().unwrap()).0
    }

    fn created(request: &PlanRequest) -> Vec<Value> {
        request
            .changes
            .iter()
            .map(|c| zeabur_plan::created_object(c).unwrap().unwrap())
            .collect()
    }

    #[test]
    fn a_page_server_is_the_error_pages_template_with_the_project_html() {
        let request = PlanRequest {
            changes: vec![Change::PageServer(ErrorPageHtml {
                maintenance: Some("<p>Back soon</p>".to_owned()),
                ..ErrorPageHtml::default()
            })],
        };
        let objects = created(&opened(&fixture(), request).unwrap().request);
        let named = |kind: &str, name: &str| {
            objects.iter().find(|o| {
                o["kind"] == kind
                    && o.pointer("/metadata/name").and_then(Value::as_str) == Some(name)
            })
        };
        let pages = named("ConfigMap", "error-pages").unwrap();
        assert_eq!(pages["data"]["maintenance.html"], "<p>Back soon</p>");
        assert!(
            pages["data"]["502.html"]
                .as_str()
                .unwrap()
                .contains("Bad gateway")
        );
        let service = named("Service", "error-pages").unwrap();
        assert_eq!(service.pointer("/metadata/namespace"), Some(&json!("shop")));
        assert!(
            zeabur_model::adapters::error_pages::page_server(
                &serde_json::from_value(service.clone()).unwrap()
            )
            .is_some()
        );
    }

    #[test]
    fn a_wrong_input_points_at_its_field() {
        let catalog = fixture();
        let request = PlanRequest {
            changes: vec![Change::Template(TemplateChange {
                record_release: false,
                display_name: None,
                edits: BTreeMap::new(),
                template: "wordpress".to_owned(),
                revision: catalog.template("wordpress").unwrap().revision,
                domain: Some("blog.example.com".to_owned()),
                inputs: [("adminEmail".to_owned(), "nope".to_owned())].into(),
            })],
        };
        let problem = opened(&catalog, request).unwrap_err().0;
        assert_eq!(problem.kind, Kind::Invalid);
        assert_eq!(
            problem.at.and_then(|a| a.field).as_deref(),
            Some("inputs.adminEmail")
        );
    }

    #[test]
    fn a_form_needs_the_current_revision() {
        let catalog = fixture();
        let stale: PlanRequest = serde_json::from_value(json!({"changes": [
            {"op": "template", "template": "miniflux", "revision": "old",
             "domain": "rss.example.com"},
        ]}))
        .unwrap();
        let problem = opened(&catalog, stale).unwrap_err().0;
        assert_eq!(problem.kind, Kind::Conflict, "{problem:?}");
        assert_eq!(problem.at.map(|a| a.change), Some(0));
    }

    #[test]
    fn a_generated_input_opens_as_a_secret_whose_value_the_apply_makes() {
        let catalog = fixture();
        let request: PlanRequest = serde_json::from_value(json!({"changes": [
            {"op": "template", "template": "miniflux",
             "revision": catalog.template("miniflux").unwrap().revision,
             "domain": "rss.example.com"},
        ]}))
        .unwrap();
        let opened = opened(&catalog, request).unwrap();
        let Some(Change::Create {
            object, generate, ..
        }) = opened.request.changes.first()
        else {
            panic!("no create first: {:?}", opened.request.changes);
        };
        assert_eq!(object["kind"], "Secret");
        assert_eq!(object["metadata"]["name"], "miniflux-secrets");
        assert_eq!(object.get("stringData"), None);
        let keys: Vec<&str> = generate.keys().map(String::as_str).collect();
        assert_eq!(keys, ["admin-password"]);
    }

    /// `zeaburctl templates export` prints what the web interface's plan writes: its Secrets and
    /// the template's objects, opened and planned as a deploy from the form is.
    #[test]
    fn an_export_is_what_the_plan_of_the_form_writes() {
        let catalog = fixture();
        let inputs: BTreeMap<String, String> =
            [("adminEmail".to_owned(), "me@example.com".to_owned())].into();
        let mut exported_inputs = inputs.clone();
        exported_inputs.extend([
            (DOMAIN_INPUT.to_owned(), "blog.example.com".to_owned()),
            (CLUSTER_ISSUER_INPUT.to_owned(), "letsencrypt".to_owned()),
        ]);
        let exported = catalog
            .export(
                "wordpress",
                &RenderOptions {
                    namespace: "shop",
                    inputs: &exported_inputs,
                },
            )
            .unwrap();
        let request = PlanRequest {
            changes: vec![Change::Template(TemplateChange {
                record_release: false,
                display_name: None,
                edits: BTreeMap::new(),
                template: "wordpress".to_owned(),
                revision: catalog.template("wordpress").unwrap().revision,
                domain: Some("blog.example.com".to_owned()),
                inputs,
            })],
        };
        let opened = opened(&catalog, request).unwrap().request;
        let kinds: Vec<zeabur_plan::ServedKind> = exported
            .iter()
            .map(|o| {
                let api_version = o["apiVersion"].as_str().unwrap();
                let kind = o["kind"].as_str().unwrap();
                zeabur_plan::ServedKind {
                    group: api_version
                        .rsplit_once('/')
                        .map_or("", |(group, _)| group)
                        .to_owned(),
                    kind: kind.to_owned(),
                    plural: format!("{}s", kind.to_lowercase()),
                    namespaced: true,
                }
            })
            .collect();
        let snapshot = zeabur_graph::Snapshot {
            namespace: "shop".to_owned(),
            ..zeabur_graph::Snapshot::default()
        };
        let input = zeabur_plan::Input {
            cluster: zeabur_plan::ClusterInputs {
                kinds: &kinds,
                ..zeabur_plan::ClusterInputs::default()
            },
            ..zeabur_plan::Input::new(&snapshot, "2026-11-27T00:00:00Z")
        };
        let plan = zeabur_plan::plan(input, &opened).unwrap();
        let key = |o: &Value| format!("{}/{}", o["kind"], o["metadata"]["name"]);
        let written: BTreeMap<String, Value> = plan
            .objects
            .into_iter()
            .map(|o| {
                let zeabur_plan::Write::Create { body, .. } = o.write else {
                    panic!("not a create: {:?}", o.target);
                };
                (key(&body), body)
            })
            .collect();
        // The plan leaves a stand-in for each generated value, which the apply fills in.
        let exported: BTreeMap<String, Value> = exported
            .into_iter()
            .map(|mut o| {
                if let Some(data) = o.get_mut("stringData").and_then(Value::as_object_mut) {
                    for value in data.values_mut() {
                        *value = json!(zeabur_plan::FILLED_AT_APPLY);
                    }
                }
                (key(&o), o)
            })
            .collect();
        assert_eq!(exported, written);
    }
}
