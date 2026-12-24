//! The templates of Zeabur Catalog Zeabur offers ([`zeabur_catalog::Catalog`]), from the snapshot
//! of its API ([`crate::cluster::catalog`]).
//!
//! For each one: what it asks for, what it requests, whether the components it needs are there,
//! and what its pods use when idle ([`zeabur_catalog::measured`]).
//!
//! Whether a component is there follows [the catalogue's rules for clients][template-clients].
//!
//! [template-clients]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/template-clients.mdx

use std::collections::BTreeMap;

use axum::extract::{RawQuery, State};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_catalog::readme::{Block, Language};
use zeabur_catalog::templates::{Reference, TemplateGroup, TemplateInput, TemplateService};
use zeabur_catalog::{Component, RenderError};
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::ServedResource;
use zeabur_model::{ResourceList, WorkloadRef};

use crate::cluster::capacity::Amount;
use crate::cluster::catalog::Current;
use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// A template of Zeabur Catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateView {
    /// Its id (`miniflux`).
    pub id: String,
    /// The application's name (`Miniflux`).
    pub name: String,
    /// What the application is, in one sentence, in English: the catalogue's `summary`.
    pub tagline: String,
    /// The tagline in other languages (`zh-TW`, `zh-CN`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tagline_locales: BTreeMap<String, String>,
    /// The licence of the application and its images (SPDX).
    pub license: String,
    /// The application's home page.
    pub homepage: String,
    /// The template's documentation, from the `org.opencontainers.image.documentation`
    /// annotation of its objects, when that is an https URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub documentation: Option<String>,
    /// The application's version (`2.2.0`).
    pub version: String,
    /// The template's revision, which a `template` change made from this view names.
    pub revision: String,
    /// The labels of its objects, which the Secrets of generated values carry too.
    pub labels: BTreeMap<String, String>,
    /// The components it needs, and whether each one is there.
    pub requires: Vec<Requirement>,
    /// Its services.
    pub services: Vec<TemplateService>,
    /// The workload that takes the name a person gives the deploy; absent for a template without
    /// one, such as a database.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main: Option<WorkloadRef>,
    /// What its services request in all: what the scheduler must find free.
    pub requests: ResourceList,
    /// What a person gives or the browser generates.
    pub inputs: Vec<TemplateInput>,
    /// The blocks of the deploy form, in order, after the inputs without a group.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<TemplateGroup>,
    /// What to know before deploying it, in one paragraph, in English; empty when it has none.
    pub summary: String,
    /// The summary in other languages (`zh-TW`, `zh-CN`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub summary_locales: BTreeMap<String, String>,
    /// What to know before deploying it, with how to contain each. In English, with the other
    /// languages in `locales`.
    pub risks: Vec<zeabur_catalog::templates::TemplateRisk>,
    /// It routes a domain: a deploy gives one.
    pub needs_domain: bool,
    /// It asks cert-manager for certificates through the cluster's issuer (`GET /api/v1/cluster`,
    /// `domains.clusterIssuer`).
    pub needs_cluster_issuer: bool,
    /// What its pods use when idle; absent until Zeabur Catalog has measured it.
    pub idle: Option<zeabur_catalog::IdleUse>,
}

/// A component a template needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Requirement {
    /// The capability (`databases`).
    pub capability: String,
    /// The component (`cloudnative-pg`); absent when any component of the capability does.
    pub component: Option<String>,
    /// The component's name (`CloudNativePG`), or the capability's when any component does.
    pub name: String,
    /// Whether it is there.
    pub state: RequirementState,
}

/// Whether a component a template needs is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RequirementState {
    /// kube-apiserver serves its API.
    Installed,
    /// kube-apiserver serves none of its API: install it first.
    Missing,
    /// Zeabur cannot tell.
    Unknown,
}

/// The templates Zeabur offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateList {
    /// Every template, by id.
    pub items: Vec<TemplateView>,
}

/// The templates Zeabur offers, with what each one needs and whether the cluster has the
/// components for it, read as the person.
#[utoipa::path(get, path = "/api/v1/cluster/templates", tag = "cluster", operation_id = "listTemplates",
    responses((status = 200, body = TemplateList)))]
pub(crate) async fn list(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<TemplateList>, ApiError> {
    let current = crate::cluster::catalog::current(&state).await;
    let templates = current
        .templates
        .templates()
        .map_err(|e| render_problem(&e))?;
    let served = cluster.served_resources().await.ok();
    let items = templates
        .into_iter()
        .map(|t| view(&current, t, served.as_deref()))
        .collect();
    Ok(Json(TemplateList { items }))
}

/// A template Zeabur offers, what it needs, and what its pods use when idle, so a deploy can
/// say whether the cluster has room for it. Readable by every signed-in person.
#[utoipa::path(get, path = "/api/v1/cluster/templates/{template}", tag = "cluster", operation_id = "getTemplate",
    params(("template" = String, Path, description = "The template's id (`error-pages`).")),
    responses((status = 200, body = TemplateView), Problems<404>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(template): Path<String>,
) -> Result<Json<TemplateView>, ApiError> {
    let current = crate::cluster::catalog::current(&state).await;
    let template = current
        .templates
        .template(&template)
        .map_err(|e| render_problem(&e))?;
    let served = cluster.served_resources().await.ok();
    Ok(Json(view(&current, template, served.as_deref())))
}

/// A template's README.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateReadme {
    /// The language it is in: the one asked for, else English.
    pub language: Language,
    /// Its blocks.
    pub blocks: Vec<Block>,
}

/// The `language` parameter of a template's README (for the description; parsed by hand).
#[expect(
    dead_code,
    reason = "describes the parameter in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct ReadmeQuery {
    /// The language to read it in; English when the release has no README in it.
    language: Option<Language>,
}

/// The README of a template Zeabur offers, as a tree of headings, paragraphs, lists, code and
/// links, in the language asked for, else in English. Raw HTML, images and links that are not
/// http or https are left out. `404` when the catalog release has no README for it.
#[utoipa::path(get, path = "/api/v1/cluster/templates/{template}/readme", tag = "cluster", operation_id = "getTemplateReadme",
    params(("template" = String, Path, description = "The template's id (`ghost`)."), ReadmeQuery),
    responses((status = 200, body = TemplateReadme), Problems<404>, Problems<503>))]
pub(crate) async fn readme(
    State(state): State<AppState>,
    Person(_): Person,
    Path(template): Path<String>,
    RawQuery(query): RawQuery,
) -> Result<Json<TemplateReadme>, ApiError> {
    let wanted = language(query.as_deref())?;
    let current = crate::cluster::catalog::current(&state).await;
    let not_found = || {
        ApiError::from(Problem::new(
            Kind::NotFound,
            format!("Zeabur Catalog has no README for the template {template:?}."),
        ))
    };
    let (Some(snapshot), Some(id)) = (&current.snapshot, current.templates.id(&template)) else {
        return Err(not_found());
    };
    let (language, blocks) = state
        .catalog
        .readme(snapshot, id, wanted)
        .await?
        .ok_or_else(not_found)?;
    Ok(Json(TemplateReadme { language, blocks }))
}

/// The `language` of `query`; English when it names none.
fn language(query: Option<&str>) -> Result<Language, ApiError> {
    let Some((_, value)) = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .find(|(name, _)| name == "language")
    else {
        return Ok(Language::default());
    };
    Language::ALL
        .into_iter()
        .find(|l| l.tag() == value)
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::BadRequest,
                format!("`language` must be en, zh-TW or zh-CN, not {value:?}."),
            ))
        })
}

pub(super) fn render_problem(error: &RenderError) -> ApiError {
    let kind = if matches!(error, RenderError::UnknownTemplate(_)) {
        Kind::NotFound
    } else {
        Kind::Internal
    };
    ApiError::from(Problem::new(kind, error.to_string()))
}

fn view(
    current: &Current,
    template: zeabur_catalog::Template,
    served: Option<&[ServedResource]>,
) -> TemplateView {
    let mut requests = Amount::default();
    for service in &template.services {
        requests.add(Amount::of(&service.requests));
    }
    TemplateView {
        requires: template
            .requires
            .iter()
            .map(|r| requirement(&current.components, r, served))
            .collect(),
        requests: ResourceList::amounts(requests.cpu, requests.memory),
        idle: current.templates.idle(&template.id),
        id: template.id,
        name: template.name,
        tagline: template.tagline,
        tagline_locales: template.tagline_locales,
        license: template.license,
        homepage: template.homepage,
        documentation: template.documentation,
        version: template.version,
        revision: template.revision,
        labels: template.labels,
        services: template.services,
        main: template.main,
        inputs: template.inputs,
        groups: template.groups,
        summary: template.summary,
        summary_locales: template.summary_locales,
        risks: template.risks,
        needs_domain: template.needs_domain,
        needs_cluster_issuer: template.needs_cluster_issuer,
    }
}

/// `wanted`, and whether kube-apiserver serves the CustomResourceDefinitions its components are
/// detected by.
fn requirement(
    catalogue: &[Component],
    wanted: &Reference,
    served: Option<&[ServedResource]>,
) -> Requirement {
    let components: Vec<&Component> = catalogue
        .iter()
        .filter(|c| match wanted {
            Reference::Component(id) => c.id == *id,
            Reference::Capability(capability) => c.capability == *capability,
        })
        .collect();
    let crds: Vec<&String> = components.iter().flat_map(|c| &c.detection.crds).collect();
    let state = match served {
        _ if crds.is_empty() => RequirementState::Unknown,
        None => RequirementState::Unknown,
        Some(served) if crds.iter().any(|crd| is_served(served, crd)) => {
            RequirementState::Installed
        }
        Some(_) => RequirementState::Missing,
    };
    let (capability, component) = match wanted {
        Reference::Component(id) => (components.first().map_or(id, |c| &c.capability), Some(id)),
        Reference::Capability(capability) => (capability, None),
    };
    Requirement {
        capability: capability.clone(),
        component: component.cloned(),
        name: match components.as_slice() {
            [one] => one.display_name.clone(),
            _ => capability.clone(),
        },
        state,
    }
}

/// Whether discovery names the resource of the CustomResourceDefinition `crd`, whose name is
/// `<plural>.<group>`.
fn is_served(served: &[ServedResource], crd: &str) -> bool {
    served
        .iter()
        .any(|r| crd.split_once('.') == Some((r.resource.as_str(), r.group.as_str())))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;

    use serde_json::{Value, json};
    use zeabur_catalog::Detection;

    use super::*;

    const CASES: &str = concat!(env!("ZEABUR_CATALOG"), "/conformance/template");

    fn component(case: &Value) -> Component {
        let id = case["id"].as_str().unwrap();
        let capability = case["provides"]["capability"].as_str().unwrap();
        let crds = case["detection"]["crds"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|crd| crd.as_str().unwrap().to_owned())
            .collect();
        Component {
            id: id.to_owned(),
            capability: capability.to_owned(),
            display_name: id.to_owned(),
            homepage: String::new(),
            license: String::new(),
            summary: BTreeMap::new(),
            distributions: Vec::new(),
            kube_version: String::new(),
            detection: Detection {
                crds,
                ..Detection::default()
            },
            tested_version: None,
            unsupported: None,
            memory: None,
        }
    }

    /// Runs each requires case of the catalogue's `conformance/template/`.
    #[test]
    fn finds_what_a_template_requires_as_the_catalogue_cases_want() {
        let mut ran = false;
        for entry in fs::read_dir(CASES).unwrap() {
            let path = entry.unwrap().path();
            let case: Value = serde_saphyr::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
            let Some(requires) = case["requires"].as_array() else {
                continue;
            };
            ran = true;
            let catalogue: Vec<Component> = case["components"]
                .as_array()
                .unwrap()
                .iter()
                .map(component)
                .collect();
            let served: Option<Vec<ServedResource>> = case.get("served").map(|served| {
                served
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| {
                        let resource = r["resource"].as_str().unwrap();
                        ServedResource::readable(
                            r["group"].as_str().unwrap(),
                            "v1",
                            resource,
                            resource,
                            true,
                        )
                    })
                    .collect()
            });
            let got: serde_json::Map<String, Value> = requires
                .iter()
                .map(|wanted| {
                    let wanted: Reference = serde_json::from_value(wanted.clone()).unwrap();
                    let (Reference::Capability(name) | Reference::Component(name)) = &wanted;
                    let state = requirement(&catalogue, &wanted, served.as_deref()).state;
                    (name.clone(), json!(state))
                })
                .collect();
            assert_eq!(Value::Object(got), case["want"], "{}", path.display());
        }
        assert!(ran, "no requires cases in {CASES}");
    }

    #[test]
    fn names_the_component_a_template_requires() {
        let catalogue = zeabur_catalog::catalogue(&zeabur_catalog::api::fixture().unwrap());
        assert_eq!(
            requirement(
                &catalogue,
                &Reference::Component("cloudnative-pg".to_owned()),
                None
            )
            .name,
            "CloudNativePG"
        );
    }
}
