//! The `template` and `pageServer` changes: a template of Zeabur Catalog, rendered for the project
//! ([`zeabur_catalog::Catalog`]) and opened into the `create` of each object.
//!
//! A `pageServer` change is the `error-pages` template with the project's HTML in its ConfigMap of
//! pages. Each object goes as one YAML document, as a person's own YAML does, so the plan checks
//! its kind with discovery and sends every write as a dry run first.

mod database;
mod mariadb;

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::State;
use serde::{Deserialize, Serialize};
#[expect(
    clippy::disallowed_types,
    reason = "templates render objects of any kind"
)]
use serde_json::Value;
use utoipa::ToSchema;
use zeabur_catalog::templates::{
    CLUSTER_ISSUER_INPUT, DOMAIN_INPUT, INPUTS_ANNOTATION, INSTANCE_LABEL, REVISION_ANNOTATION,
    TEMPLATE_LABEL, annotate,
};
use zeabur_catalog::{Catalog, Encoding, RenderError, RenderOptions, Rendered, Template};
use zeabur_core::problem::{Kind, Problem, ProblemAt};
use zeabur_kube::k8s_openapi::api::core::v1::{ConfigMap, Secret};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_plan::{Change, ErrorPageHtml, PlanRequest, Random, RandomEncoding, Warning};

use crate::error::{ApiError, Problems, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// The template a `pageServer` change deploys.
pub(crate) const PAGE_SERVER_TEMPLATE: &str = "error-pages";

/// A request with its templates opened.
#[derive(Debug)]
pub(crate) struct Opened {
    pub(crate) request: PlanRequest,
    /// Each template that runs on some architectures only.
    pub(crate) placements: Vec<Placement>,
}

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

/// `request` with each `template` and `pageServer` change opened into the `create` of each object
/// of its template; the request as it is when it has none.
///
/// # Errors
///
/// `422` when a template's domain or inputs fail the catalogue's checks, or the template needs a
/// `ClusterIssuer` and Zeabur has none; `404` for a template Zeabur does not offer; `500` when a
/// template it offers does not render.
pub(crate) fn open(
    catalog: &Catalog,
    namespace: &str,
    cluster_issuer: Option<&str>,
    request: PlanRequest,
) -> Result<Opened, ApiError> {
    if !request
        .changes
        .iter()
        .any(|c| matches!(c, Change::PageServer(_) | Change::Template(_)))
    {
        return Ok(Opened {
            request,
            placements: Vec::new(),
        });
    }
    let mut changes = Vec::with_capacity(request.changes.len());
    let mut placements = Vec::new();
    for (index, change) in request.changes.into_iter().enumerate() {
        let objects = if let Change::Template(template) = &change {
            let offered = catalog
                .template(&template.template)
                .map_err(|e| problem(&e, index, &template.template))?;
            let (rendered, annotations) = render(
                catalog,
                &offered,
                namespace,
                cluster_issuer,
                template.domain.as_deref(),
                &template.inputs,
                index,
            )?;
            changes.extend(generated_secrets(&rendered, &annotations)?);
            let objects = rendered.objects;
            if !offered.architectures.is_empty() {
                placements.push(Placement {
                    template: template.template.clone(),
                    architectures: offered.architectures,
                    selected: zeabur_catalog_engine::install::selects_architecture(&Value::Array(
                        objects.clone(),
                    )),
                });
            }
            objects
        } else if let Change::PageServer(pages) = &change {
            let failed = |e: RenderError| problem(&e, index, PAGE_SERVER_TEMPLATE);
            let template = catalog.template(PAGE_SERVER_TEMPLATE).map_err(failed)?;
            let inputs = given(&template, cluster_issuer, None, &BTreeMap::new());
            let mut objects = catalog
                .render(
                    PAGE_SERVER_TEMPLATE,
                    &RenderOptions {
                        namespace,
                        inputs: &inputs,
                    },
                )
                .map_err(failed)?
                .objects;
            for object in &mut objects {
                write_pages(object, pages);
            }
            objects
        } else {
            changes.push(change);
            continue;
        };
        for object in objects {
            let yaml = serde_saphyr::to_string(&object).map_err(|e| {
                ApiError::from(Problem::new(
                    Kind::Internal,
                    format!("Zeabur could not write a template's object as YAML: {e}"),
                ))
            })?;
            changes.push(Change::Create {
                // Opened from `yaml`, so the raw `object` stays empty.
                object: Value::Null,
                yaml: Some(yaml),
                generate: BTreeMap::new(),
            });
        }
    }
    Ok(Opened {
        request: PlanRequest { changes },
        placements,
    })
}

/// Checks each `template` and `upgradeTemplate` change against the form it came from: `409` when
/// the template's revision is not the one the form was built from.
pub(crate) fn check_forms(catalog: &Catalog, request: &PlanRequest) -> Result<(), ApiError> {
    for (index, change) in request.changes.iter().enumerate() {
        let (id, revision) = if let Change::Template(change) = change {
            (&change.template, &change.revision)
        } else if let Change::UpgradeTemplate(change) = change {
            (&change.template, &change.revision)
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
    }
    Ok(())
}

/// A create of a Secret for each name the generated inputs of `rendered` share, with the
/// install's labels and `annotations`. The apply makes the values.
fn generated_secrets(
    rendered: &Rendered,
    annotations: &BTreeMap<String, String>,
) -> Result<Vec<Change>, ApiError> {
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
            })
        })
        .collect()
}

fn at(change: usize, problem: Problem) -> ApiError {
    ApiError::from(Problem {
        at: Some(ProblemAt {
            change,
            line: None,
            field: None,
        }),
        ..problem
    })
}

/// What `template` renders for [`given`] inputs, each object with the install's annotations, and
/// those annotations.
pub(crate) fn render(
    catalog: &Catalog,
    template: &Template,
    namespace: &str,
    cluster_issuer: Option<&str>,
    domain: Option<&str>,
    inputs: &BTreeMap<String, String>,
    index: usize,
) -> Result<(Rendered, BTreeMap<String, String>), ApiError> {
    let mut inputs = given(template, cluster_issuer, domain, inputs);
    let annotations = template.annotations(&inputs);
    let database = database::Options::take(&template.id, &mut inputs);
    let mut rendered = catalog
        .render(
            &template.id,
            &RenderOptions {
                namespace,
                inputs: &inputs,
            },
        )
        .map_err(|e| problem(&e, index, &template.id))?;
    if let Some(database) = database {
        database
            .configure(&mut rendered)
            .map_err(|detail| at(index, Problem::new(Kind::Invalid, detail)))?;
    }
    for object in &mut rendered.objects {
        annotate(object, &annotations);
    }
    Ok((rendered, annotations))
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
        items
            .entry((template.clone(), instance.clone()))
            .or_insert_with(|| DeployedTemplate {
                template: template.clone(),
                instance: instance.clone(),
                revision: annotation(REVISION_ANNOTATION).cloned(),
                domain: inputs.remove(DOMAIN_INPUT),
                inputs,
            });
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
    use serde_json::json;
    use zeabur_plan::TemplateChange;

    use super::*;

    fn fixture() -> Catalog {
        Catalog::new(&zeabur_catalog::api::fixture().unwrap()).0
    }

    fn created(request: &PlanRequest) -> Vec<Value> {
        request
            .changes
            .iter()
            .map(|c| {
                let Change::Create {
                    yaml: Some(yaml), ..
                } = c
                else {
                    panic!("not a create from YAML: {c:?}");
                };
                serde_saphyr::from_str(yaml).unwrap()
            })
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
        let objects = created(&open(&fixture(), "shop", None, request).unwrap().request);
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
        let request = PlanRequest {
            changes: vec![Change::Template(TemplateChange {
                template: "wordpress".to_owned(),
                revision: String::new(),
                domain: Some("blog.example.com".to_owned()),
                inputs: [("adminEmail".to_owned(), "nope".to_owned())].into(),
            })],
        };
        let problem = open(&fixture(), "shop", Some("letsencrypt"), request)
            .unwrap_err()
            .0;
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
        let problem = check_forms(&catalog, &stale).unwrap_err().0;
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
        let opened = open(&catalog, "shop", Some("letsencrypt"), request).unwrap();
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
                template: "wordpress".to_owned(),
                revision: catalog.template("wordpress").unwrap().revision,
                domain: Some("blog.example.com".to_owned()),
                inputs,
            })],
        };
        check_forms(&catalog, &request).unwrap();
        let opened = open(&catalog, "shop", Some("letsencrypt"), request)
            .unwrap()
            .request;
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
                let zeabur_plan::Write::Create { body } = o.write else {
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
