//! The templates of Zeabur Catalog: what each one asks for, and its objects for one namespace.
//!
//! Rendering follows [the catalogue's rules for clients][template-clients], and the tests run the
//! catalogue's cases in `conformance/template/`. `manifests.yaml` allows field substitution only.
//! This module reads `{{ <field> }}` and refuses every other action.
//!
//! [template-clients]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/template-clients.mdx

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use utoipa::ToSchema;
use zeabur_catalog_format::api::{Entry, TemplateFile};
use zeabur_catalog_format::common::{self as format, Generate};
use zeabur_catalog_format::template;
use zeabur_kube::k8s_openapi::api::core::v1::Secret;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_model::adapters::documentation as documentation_of;
use zeabur_model::kernel::dns::{is_dns_label, is_hostname};

use crate::bundle;

/// The labels the catalogue's renderer adds to every object of an install.
const INSTANCE_LABEL: &str = "app.kubernetes.io/instance";
const TEMPLATE_LABEL: &str = "templates.zeabur.com/template";
const VERSION_LABEL: &str = "app.kubernetes.io/version";

/// A template of Zeabur Catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Template {
    /// Its id, the directory name in the catalogue (`miniflux`).
    pub id: String,
    /// The application's name (`Miniflux`).
    pub name: String,
    /// The application's version, the tag of its main image (`2.3.4`).
    pub version: String,
    /// Zeabur Catalog's `sourceDigest` of its directory (`h1:…`). A `template` change names the
    /// revision its form was built from.
    pub revision: String,
    /// The labels of every object of an install, and of the Secrets of its generated inputs:
    /// `app.kubernetes.io/instance` and `templates.zeabur.com/template` (its id) and
    /// `app.kubernetes.io/version`.
    pub labels: BTreeMap<String, String>,
    /// What the application is, in one sentence, in English: the catalogue's `summary`.
    pub tagline: String,
    /// The tagline in other languages (`zh-TW`, `zh-CN`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tagline_locales: BTreeMap<String, String>,
    /// The licence of the application and its images (SPDX).
    pub license: String,
    /// The application's home page.
    pub homepage: String,
    /// The template's documentation: the first `org.opencontainers.image.documentation`
    /// annotation of its objects that is an https URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub documentation: Option<String>,
    /// The components it needs.
    pub requires: Vec<Reference>,
    /// Its services, with what each one requests.
    pub services: Vec<TemplateService>,
    /// What a person gives or the browser generates.
    pub inputs: Vec<TemplateInput>,
    /// What to know before deploying it, in one paragraph, in English. Empty when the template
    /// has none.
    pub summary: String,
    /// The summary in other languages (`zh-TW`, `zh-CN`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub summary_locales: BTreeMap<String, String>,
    /// What to know before deploying it, and how to contain each risk. In English, with the
    /// other languages in `locales`.
    pub risks: Vec<TemplateRisk>,
    /// It routes a domain: a deploy gives `domain`.
    pub needs_domain: bool,
    /// It asks cert-manager for certificates: a deploy needs the cluster's issuer.
    pub needs_cluster_issuer: bool,
}

/// A service of a template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TemplateService {
    /// The name of its workload or database object.
    pub name: String,
    /// The sum of its containers' requests, by resource (`cpu`, `memory`), as Kubernetes
    /// quantities.
    #[serde(default)]
    pub requests: BTreeMap<String, String>,
}

/// A known risk of a template, with how to contain it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TemplateRisk {
    /// The risk, in English.
    pub risk: String,
    /// How to contain it, in English.
    pub mitigation: String,
    /// The risk and its mitigation in other languages (`zh-TW`, `zh-CN`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub locales: BTreeMap<String, RiskLocale>,
}

/// A risk's words in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct RiskLocale {
    /// The risk.
    pub risk: String,
    /// How to contain it.
    pub mitigation: String,
}

/// An input of a template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateInput {
    /// Its name (`adminEmail`).
    pub name: String,
    /// The catalogue's description, in English.
    pub description: String,
    /// A short name for the field, in English, for an input a person gives.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The label and description in other languages (`zh-TW`, `zh-CN`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub locales: BTreeMap<String, InputLocale>,
    /// A deploy must give it.
    pub required: bool,
    /// The value when a deploy does not give the input.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// The regular expression the whole value matches (RE2 syntax).
    pub pattern: String,
    /// For a generated input: how to make the value. The value goes into `secret`, and a deploy
    /// never gives it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generate: Option<Generated>,
    /// The Secret key that holds a generated value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret: Option<SecretKey>,
}

/// An input's words in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct InputLocale {
    /// A short name for the field.
    pub label: String,
    /// What to give.
    pub description: String,
}

/// How to make a generated value: random bytes, then encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Generated {
    /// How many random bytes, 12 to 64.
    pub bytes: u8,
    /// How to encode them.
    pub encoding: Encoding,
}

/// The encoding of a generated value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Encoding {
    /// Unpadded base64url.
    Base64url,
    /// Lowercase hexadecimal.
    Hex,
}

/// A key of a Secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SecretKey {
    /// The Secret's name.
    pub name: String,
    /// The key.
    pub key: String,
}

/// What a deploy gives a template.
#[derive(Debug, Clone, Copy)]
pub struct RenderOptions<'a> {
    /// The namespace the objects go in.
    pub namespace: &'a str,
    /// The domain, for a template that routes one.
    pub domain: Option<&'a str>,
    /// The cert-manager `ClusterIssuer`, for a template that asks for certificates.
    pub cluster_issuer: Option<&'a str>,
    /// The values of the inputs that are not generated.
    pub inputs: &'a BTreeMap<String, String>,
}

/// Why a template does not render.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RenderError {
    /// This build does not carry the template.
    #[error("This build of Zeabur does not carry the template {0}.")]
    UnknownTemplate(String),
    /// The namespace is not a DNS label.
    #[error("The namespace {0} is not a DNS label.")]
    Namespace(String),
    /// The template routes a domain and none was given.
    #[error("This template needs a domain.")]
    NoDomain,
    /// The domain is not a DNS name, or it is an IP address.
    #[error("{0} is not a domain name.")]
    Domain(String),
    /// The template asks for certificates and the cluster has no issuer.
    #[error(
        "This template asks cert-manager for certificates, and Zeabur has no ClusterIssuer set."
    )]
    NoClusterIssuer,
    /// The issuer name is not a DNS subdomain.
    #[error("{0} is not a ClusterIssuer name.")]
    ClusterIssuer(String),
    /// A generated input was given.
    #[error("The input {0} is generated into a Secret; do not give it.")]
    Generated(String),
    /// A required input is missing.
    #[error("The input {0} is required.")]
    Missing(String),
    /// A value does not match its pattern.
    #[error("The value of {0} does not match its pattern.")]
    Pattern(String),
    /// The template has no such input.
    #[error("The template has no input {0}.")]
    UnknownInput(String),
    /// The template has an action that is not field substitution, or does not read.
    #[error("The template {template} does not read: {detail}")]
    Broken {
        /// The template.
        template: String,
        /// What is wrong.
        detail: String,
    },
}

impl RenderError {
    /// A `snake_case` code for the API's problem.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::UnknownTemplate(_) => "unknown_template",
            Self::Namespace(_) => "invalid_namespace",
            Self::NoDomain => "domain_required",
            Self::Domain(_) => "invalid_domain",
            Self::NoClusterIssuer => "cluster_issuer_required",
            Self::ClusterIssuer(_) => "invalid_cluster_issuer",
            Self::Generated(_) => "input_generated",
            Self::Missing(_) => "input_required",
            Self::Pattern(_) => "input_invalid",
            Self::UnknownInput(_) => "input_unknown",
            Self::Broken { .. } => "template_broken",
        }
    }

    /// The template is wrong, not the request.
    #[must_use]
    pub const fn is_internal(&self) -> bool {
        matches!(self, Self::Broken { .. })
    }
}

/// A capability or a component that something needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Reference {
    /// Any component of the capability (`databases`).
    Capability(String),
    /// The component with this id (`cloudnative-pg`).
    Component(String),
}

/// The templates Zeabur offers: the ones this build carries ([`Catalog::embedded`]), or those
/// Zeabur Catalog's API lists now ([`Catalog::updated`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    sources: BTreeMap<String, Source>,
}

/// A template's `template.yaml` (or why it does not read), its `manifests.yaml` and its
/// revision.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Source {
    file: Result<template::Template, String>,
    manifests: Cow<'static, str>,
    revision: String,
}

/// A template the API lists that Zeabur does not offer as listed, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dropped {
    /// The template's id.
    pub id: String,
    /// Why it is not offered.
    pub reason: String,
}

impl Catalog {
    /// The templates this build carries.
    #[must_use]
    pub fn embedded() -> Self {
        let sources = bundle::TEMPLATES
            .iter()
            .map(|(id, file, manifests)| {
                let source = Source {
                    file: serde_saphyr::from_str(file).map_err(|e| e.to_string()),
                    manifests: Cow::Borrowed(manifests),
                    revision: source_digest(file, manifests),
                };
                ((*id).to_owned(), source)
            })
            .collect();
        Self { sources }
    }

    /// The ids `listed` (the templates of `catalog.json`) names whose `sourceDigest` is not the
    /// revision offered here: the `templates/<id>.json` to fetch for [`Self::updated`]. An id
    /// that is not a DNS label is left out.
    pub fn stale<'a>(&self, listed: &'a [Entry]) -> impl Iterator<Item = &'a str> {
        listed
            .iter()
            .filter(|entry| is_dns_label(&entry.id))
            .filter(|entry| {
                self.sources
                    .get(&entry.id)
                    .is_none_or(|source| source.revision != entry.source_digest)
            })
            .map(|entry| entry.id.as_str())
    }

    /// The templates `listed` names, each from its `templates/<id>.json` in `files` when it is
    /// there and as offered here otherwise. A file is dropped when it does not read, is not the
    /// revision `listed` names, or requires a component this build does not carry, and the
    /// template offered here stays in its place.
    #[must_use]
    pub fn updated(
        &self,
        listed: &[Entry],
        files: &BTreeMap<String, Vec<u8>>,
    ) -> (Self, Vec<Dropped>) {
        let mut sources = BTreeMap::new();
        let mut dropped = Vec::new();
        for Entry { id, source_digest } in listed {
            let fetched = files.get(id).map(|file| {
                read_fetched(id, file)
                    .and_then(|source| listed_revision(source, source_digest))
                    .and_then(|source| offerable(id, source))
            });
            if let Some(Err(reason)) = &fetched {
                dropped.push(Dropped {
                    id: id.clone(),
                    reason: reason.clone(),
                });
            }
            let source = match fetched {
                Some(Ok(source)) => Some(source),
                Some(Err(_)) | None => self.sources.get(id).cloned(),
            };
            if let Some(source) = source {
                sources.insert(id.clone(), source);
            }
        }
        (Self { sources }, dropped)
    }

    /// The templates Zeabur can deploy, sorted by id. A template with an input this build cannot
    /// generate is left out.
    ///
    /// # Errors
    ///
    /// When a template does not read. A test reads every embedded one, and a fetched one is
    /// checked before it is offered.
    pub fn templates(&self) -> Result<Vec<Template>, RenderError> {
        let mut templates = Vec::with_capacity(self.sources.len());
        for (id, source) in &self.sources {
            match source.read(id) {
                Ok(template) => templates.push(template),
                Err(RenderError::UnknownTemplate(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(templates)
    }

    /// The template `id`.
    ///
    /// # Errors
    ///
    /// When the catalogue does not have it, or it does not read.
    pub fn template(&self, id: &str) -> Result<Template, RenderError> {
        self.find(id)?.read(id)
    }

    /// The objects of the template `id` for `options`, in the order of its `manifests.yaml`. They
    /// are the template author's YAML of any kind, so they stay untyped, an edge.
    ///
    /// # Errors
    ///
    /// When the catalogue does not have the template, when `options` fail the catalogue's
    /// checks, or when the template does not read.
    pub fn render(&self, id: &str, options: &RenderOptions<'_>) -> Result<Vec<Value>, RenderError> {
        render_source(id, self.find(id)?, options)
    }

    /// What deploying `id` writes, as the web interface sends it: a Secret with fresh random
    /// values for each name the generated inputs share, then the objects [`Catalog::render`]
    /// makes, each with `metadata.namespace`.
    ///
    /// A required input that is not given is the placeholder `<name>`; so are
    /// a missing domain (`<domain>`) and issuer (`<clusterIssuer>`) the template needs. Each call
    /// generates new values.
    ///
    /// # Errors
    ///
    /// As [`Catalog::render`], except for what a placeholder stands in for, and when the system
    /// random number generator fails.
    pub fn export(&self, id: &str, options: &RenderOptions<'_>) -> Result<Vec<Value>, RenderError> {
        let source = self.find(id)?;
        let template = source.read(id)?;
        check(&template, options, Missing::Placeholder)?;
        let placeholder = |name: &str| format!("<{name}>");
        let mut inputs = options.inputs.clone();
        for input in &template.inputs {
            if input.generate.is_none() && input.required {
                inputs
                    .entry(input.name.clone())
                    .or_insert_with(|| placeholder(&input.name));
            }
        }
        let domain = options
            .domain
            .filter(|d| !d.is_empty())
            .map(str::to_owned)
            .or_else(|| template.needs_domain.then(|| placeholder("domain")));
        let cluster_issuer = options
            .cluster_issuer
            .filter(|i| !i.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                template
                    .needs_cluster_issuer
                    .then(|| placeholder("clusterIssuer"))
            });
        let filled = RenderOptions {
            namespace: options.namespace,
            domain: domain.as_deref(),
            cluster_issuer: cluster_issuer.as_deref(),
            inputs: &inputs,
        };
        let mut objects = generated_secrets(&template)?;
        objects.extend(render_file(&template, source, &filled)?);
        for object in &mut objects {
            if let Some(metadata) = object.get_mut("metadata").and_then(Value::as_object_mut) {
                metadata.insert("namespace".to_owned(), json!(options.namespace));
            }
        }
        Ok(objects)
    }

    fn find(&self, id: &str) -> Result<&Source, RenderError> {
        self.sources
            .get(id)
            .ok_or_else(|| RenderError::UnknownTemplate(id.to_owned()))
    }
}

impl Source {
    fn read(&self, id: &str) -> Result<Template, RenderError> {
        read(id, &self.file, &self.manifests, &self.revision)
    }
}

/// Zeabur Catalog's `sourceDigest` of a template directory that holds `template.yaml` and
/// `manifests.yaml`: Go's `dirhash.Hash1`, the SHA-256 of one `<SHA-256 in hex>  <name>` line per
/// file in name order, in base64 after `h1:`.
fn source_digest(file: &str, manifests: &str) -> String {
    let mut summary = Sha256::new();
    for (name, text) in [("manifests.yaml", manifests), ("template.yaml", file)] {
        summary.update(format!("{}  {name}\n", hex::encode(Sha256::digest(text))));
    }
    format!("h1:{}", STANDARD.encode(summary.finalize()))
}

/// The template in `templates/<id>.json`.
fn read_fetched(id: &str, file: &[u8]) -> Result<Source, String> {
    let file: TemplateFile = serde_json::from_slice(file).map_err(|e| e.to_string())?;
    if file.id != id {
        return Err(format!("its file names the template {}", file.id));
    }
    Ok(Source {
        file: Ok(file.template),
        manifests: Cow::Owned(file.manifests),
        revision: file.source_digest,
    })
}

/// `source`, when it is the revision `catalog.json` lists. A mirror updated file by file can
/// serve a newer list with an older template.
fn listed_revision(source: Source, listed: &str) -> Result<Source, String> {
    if source.revision == listed {
        Ok(source)
    } else {
        Err(format!(
            "its file is revision {}, but catalog.json lists {listed}",
            source.revision
        ))
    }
}

/// `source`, once it reads and needs only components this build carries.
fn offerable(id: &str, source: Source) -> Result<Source, String> {
    let template = source.read(id).map_err(|e| e.to_string())?;
    for wanted in &template.requires {
        if !carries(wanted) {
            let (Reference::Capability(name) | Reference::Component(name)) = wanted;
            return Err(format!(
                "it requires {name}, which this build of Zeabur does not carry"
            ));
        }
    }
    Ok(source)
}

/// Whether this build carries a component `wanted` names.
fn carries(wanted: &Reference) -> bool {
    crate::catalogue().is_ok_and(|components| {
        components.iter().any(|c| match wanted {
            Reference::Capability(name) => c.capability == *name,
            Reference::Component(name) => c.id == *name,
        })
    })
}

/// The ID of the template `id` as the embedded catalogue spells it; `None` for a name it does not
/// carry.
#[must_use]
pub fn template_id(id: &str) -> Option<&'static str> {
    bundle::TEMPLATES
        .iter()
        .find(|(name, ..)| *name == id)
        .map(|(name, ..)| *name)
}

#[expect(clippy::too_many_lines, reason = "one pass over the file's parts")]
fn read(
    id: &str,
    file: &Result<template::Template, String>,
    manifests: &str,
    revision: &str,
) -> Result<Template, RenderError> {
    let broken = |detail: String| RenderError::Broken {
        template: id.to_owned(),
        detail,
    };
    let file = file.as_ref().map_err(|e| broken(e.clone()))?.clone();
    let documentation = documentation(&parse(manifests).map_err(broken)?);
    let inputs = file
        .inputs
        .into_iter()
        .map(|input| {
            let generate = match input.generate {
                None => None,
                Some(Generate::Random { bytes, encoding }) => Some(Generated {
                    bytes,
                    encoding: match encoding {
                        format::Encoding::Base64url => Encoding::Base64url,
                        format::Encoding::Hex => Encoding::Hex,
                    },
                }),
                Some(Generate::ClusterIp | Generate::Unknown) => {
                    return Err(RenderError::UnknownTemplate(id.to_owned()));
                }
            };
            Ok(TemplateInput {
                name: input.name,
                description: input.description.trim().to_owned(),
                label: input.label,
                locales: input
                    .locales
                    .into_iter()
                    .map(|(lang, l)| {
                        let locale = InputLocale {
                            label: l.label,
                            description: l.description.trim().to_owned(),
                        };
                        (lang, locale)
                    })
                    .collect(),
                required: input.required,
                default: input.default,
                pattern: input.validation.pattern,
                generate,
                secret: input.secret.map(|s| SecretKey {
                    name: s.name,
                    key: s.key,
                }),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut names = BTreeSet::new();
    let mut secrets = BTreeSet::new();
    for input in &inputs {
        if !names.insert(input.name.as_str()) {
            return Err(broken(format!("duplicate input {}", input.name)));
        }
        if let Some(secret) = &input.secret
            && !secrets.insert((secret.name.as_str(), secret.key.as_str()))
        {
            return Err(broken(format!(
                "duplicate Secret key {}/{}",
                secret.name, secret.key
            )));
        }
    }
    let routes_domain = file.services.iter().any(|s| !s.domains.is_empty());
    let labels = [
        (INSTANCE_LABEL, id),
        (TEMPLATE_LABEL, id),
        (VERSION_LABEL, file.metadata.version.as_str()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    Ok(Template {
        id: id.to_owned(),
        name: file.metadata.name,
        version: file.metadata.version.clone(),
        revision: revision.to_owned(),
        labels,
        tagline: file.metadata.summary.trim().to_owned(),
        tagline_locales: file
            .metadata
            .locales
            .into_iter()
            .map(|(lang, l)| (lang, l.summary.trim().to_owned()))
            .collect(),
        license: file.metadata.license,
        homepage: file.metadata.homepage,
        documentation,
        requires: file
            .requires
            .into_iter()
            .map(|r| match r {
                format::Reference::Capability(name) => Reference::Capability(name),
                format::Reference::Component(name) => Reference::Component(name),
            })
            .collect(),
        services: file
            .services
            .into_iter()
            .map(|s| TemplateService {
                name: s.name,
                requests: BTreeMap::from([
                    ("cpu".to_owned(), s.resources.requests.cpu),
                    ("memory".to_owned(), s.resources.requests.memory),
                ]),
            })
            .collect(),
        inputs,
        summary: file.security.summary.trim().to_owned(),
        summary_locales: file
            .security
            .locales
            .into_iter()
            .map(|(lang, l)| (lang, l.summary.trim().to_owned()))
            .collect(),
        risks: file
            .security
            .risks
            .into_iter()
            .map(|r| TemplateRisk {
                risk: r.risk.trim().to_owned(),
                mitigation: r.mitigation.trim().to_owned(),
                locales: r
                    .locales
                    .into_iter()
                    .map(|(lang, l)| {
                        let words = RiskLocale {
                            risk: l.risk.trim().to_owned(),
                            mitigation: l.mitigation.trim().to_owned(),
                        };
                        (lang, words)
                    })
                    .collect(),
            })
            .collect(),
        needs_domain: routes_domain,
        needs_cluster_issuer: routes_domain,
    })
}

/// The first documentation URL among the objects of `nodes`, read with each field as a
/// placeholder, since a URL does not depend on what a deploy gives.
fn documentation(nodes: &[Node]) -> Option<String> {
    #[derive(Deserialize)]
    struct Object {
        #[serde(default)]
        metadata: Metadata,
    }
    #[derive(Default, Deserialize)]
    struct Metadata {
        annotations: Option<BTreeMap<String, String>>,
    }
    let text: String = nodes
        .iter()
        .map(|node| match node {
            Node::Text(text) => text.as_str(),
            Node::Field(_) => "field",
        })
        .collect();
    let objects: Vec<Option<Object>> = serde_saphyr::from_multiple(&text).ok()?;
    objects
        .iter()
        .flatten()
        .find_map(|o| documentation_of(o.metadata.annotations.as_ref()))
        .map(str::to_owned)
}

/// One Secret for each name the generated inputs share, with a new value for each, as the web
/// interface creates them in the plan that deploys the template. Each is a typed `Secret`, written
/// as the JSON object the caller gets with the rendered ones.
fn generated_secrets(template: &Template) -> Result<Vec<Value>, RenderError> {
    let mut secrets: BTreeMap<&str, BTreeMap<String, String>> = BTreeMap::new();
    for input in &template.inputs {
        let (Some(generate), Some(secret)) = (input.generate, &input.secret) else {
            continue;
        };
        let encoding = match generate.encoding {
            Encoding::Base64url => format::Encoding::Base64url,
            Encoding::Hex => format::Encoding::Hex,
        };
        let value = crate::engine::random(generate.bytes, encoding).map_err(|detail| {
            RenderError::Broken {
                template: template.id.clone(),
                detail,
            }
        })?;
        secrets
            .entry(secret.name.as_str())
            .or_default()
            .insert(secret.key.clone(), value);
    }
    secrets
        .into_iter()
        .map(|(name, data)| {
            serde_json::to_value(Secret {
                metadata: ObjectMeta {
                    name: Some(name.to_owned()),
                    labels: Some(template.labels.clone()),
                    ..ObjectMeta::default()
                },
                type_: Some("Opaque".to_owned()),
                string_data: Some(data),
                ..Secret::default()
            })
            .map_err(|e| RenderError::Broken {
                template: template.id.clone(),
                detail: e.to_string(),
            })
        })
        .collect()
}

/// The objects of the template `id` read from `source`, for `options`.
fn render_source(
    id: &str,
    source: &Source,
    options: &RenderOptions<'_>,
) -> Result<Vec<Value>, RenderError> {
    let template = source.read(id)?;
    check(&template, options, Missing::Refuse)?;
    render_file(&template, source, options)
}

/// `template`'s objects for `options`, which [`check`] has passed.
fn render_file(
    template: &Template,
    source: &Source,
    options: &RenderOptions<'_>,
) -> Result<Vec<Value>, RenderError> {
    let id = template.id.as_str();
    let broken = |detail: String| RenderError::Broken {
        template: id.to_owned(),
        detail,
    };
    let mut inputs: BTreeMap<&str, &str> = options
        .inputs
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    // An input that is not generated and not given takes its default, or is empty, as the
    // catalogue renders it.
    for input in template.inputs.iter().filter(|i| i.generate.is_none()) {
        inputs
            .entry(input.name.as_str())
            .or_insert_with(|| input.default.as_deref().unwrap_or_default());
    }
    let values = Values {
        namespace: options.namespace,
        domain: options.domain.unwrap_or_default(),
        cluster_issuer: options.cluster_issuer.unwrap_or_default(),
        inputs,
    };
    let nodes = parse(&source.manifests).map_err(broken)?;
    let mut text = String::with_capacity(source.manifests.len());
    execute(&nodes, &values, &mut text).map_err(broken)?;
    let documents: Vec<Value> =
        serde_saphyr::from_multiple(&text).map_err(|e| broken(e.to_string()))?;
    let mut objects: Vec<Value> = documents.into_iter().filter(|o| !o.is_null()).collect();
    for object in &mut objects {
        let metadata = object
            .as_object_mut()
            .map(|o| o.entry("metadata").or_insert_with(|| json!({})));
        let labels = metadata
            .and_then(Value::as_object_mut)
            .map(|m| m.entry("labels").or_insert_with(|| json!({})));
        let Some(labels) = labels.and_then(Value::as_object_mut) else {
            return Err(broken("an object without metadata labels".to_owned()));
        };
        for (k, v) in &template.labels {
            labels.insert(k.clone(), Value::from(v.as_str()));
        }
    }
    Ok(objects)
}

/// What [`check`] does with a missing domain, issuer or required input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Missing {
    /// Refuse it.
    Refuse,
    /// Let it through: [`Catalog::export`] writes a placeholder for it.
    Placeholder,
}

fn check(
    template: &Template,
    options: &RenderOptions<'_>,
    missing: Missing,
) -> Result<(), RenderError> {
    let refuse = missing == Missing::Refuse;
    if !is_dns_label(options.namespace) {
        return Err(RenderError::Namespace(options.namespace.to_owned()));
    }
    match options.domain.filter(|d| !d.is_empty()) {
        Some(domain) if !is_hostname(domain) || domain.parse::<IpAddr>().is_ok() => {
            return Err(RenderError::Domain(domain.to_owned()));
        }
        None if refuse && template.needs_domain => return Err(RenderError::NoDomain),
        Some(_) | None => {}
    }
    match options.cluster_issuer.filter(|i| !i.is_empty()) {
        Some(issuer) if !is_hostname(issuer) => {
            return Err(RenderError::ClusterIssuer(issuer.to_owned()));
        }
        None if refuse && template.needs_cluster_issuer => {
            return Err(RenderError::NoClusterIssuer);
        }
        Some(_) | None => {}
    }
    for input in &template.inputs {
        let value = options.inputs.get(&input.name);
        if input.generate.is_some() {
            if value.is_some() {
                return Err(RenderError::Generated(input.name.clone()));
            }
            continue;
        }
        match value {
            None if refuse && input.required => {
                return Err(RenderError::Missing(input.name.clone()));
            }
            None => {}
            Some(value) => {
                let pattern = Regex::new(&format!(r"\A(?:{})\z", input.pattern)).map_err(|e| {
                    RenderError::Broken {
                        template: template.id.clone(),
                        detail: format!("the pattern of {}: {e}", input.name),
                    }
                })?;
                if !pattern.is_match(value) {
                    return Err(RenderError::Pattern(input.name.clone()));
                }
            }
        }
    }
    if let Some(unknown) = options
        .inputs
        .keys()
        .find(|k| !template.inputs.iter().any(|i| &i.name == *k))
    {
        return Err(RenderError::UnknownInput(unknown.clone()));
    }
    Ok(())
}

/// A field of the data a template reads.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Field {
    Namespace,
    Domain,
    ClusterIssuer,
    Input(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Node {
    Text(String),
    Field(Field),
}

fn parse(text: &str) -> Result<Vec<Node>, String> {
    let mut nodes = Vec::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("{{") {
        let (inner, next) = after
            .split_once("}}")
            .ok_or_else(|| "an action has no closing }}".to_owned())?;
        if !before.is_empty() {
            nodes.push(Node::Text(before.to_owned()));
        }
        nodes.push(Node::Field(field(inner.trim_matches(is_go_space))?));
        rest = next;
    }
    if !rest.is_empty() {
        nodes.push(Node::Text(rest.to_owned()));
    }
    Ok(nodes)
}

/// The white space that Go's `text/template` skips around an action.
const fn is_go_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

fn field(name: &str) -> Result<Field, String> {
    match name {
        ".Namespace" => Ok(Field::Namespace),
        ".Domain" => Ok(Field::Domain),
        ".ClusterIssuer" => Ok(Field::ClusterIssuer),
        _ => name
            .strip_prefix(".Inputs.")
            .filter(|n| is_input_name(n))
            .map(|n| Field::Input(n.to_owned()))
            .ok_or_else(|| format!("Zeabur does not run the action {{{{ {name} }}}}")),
    }
}

/// An input name: `^[A-Za-z][A-Za-z0-9_]*$`, as the catalogue's schema defines it.
fn is_input_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

struct Values<'a> {
    namespace: &'a str,
    domain: &'a str,
    cluster_issuer: &'a str,
    inputs: BTreeMap<&'a str, &'a str>,
}

impl Values<'_> {
    fn get(&self, field: &Field) -> Result<&str, String> {
        match field {
            Field::Namespace => Ok(self.namespace),
            Field::Domain => Ok(self.domain),
            Field::ClusterIssuer => Ok(self.cluster_issuer),
            // Go's `missingkey=error`: an input the template does not declare, or a generated one.
            Field::Input(name) => self
                .inputs
                .get(name.as_str())
                .copied()
                .ok_or_else(|| format!("it reads the input {name}, which has no value")),
        }
    }
}

fn execute(nodes: &[Node], values: &Values<'_>, out: &mut String) -> Result<(), String> {
    for node in nodes {
        match node {
            Node::Text(text) => out.push_str(text),
            Node::Field(field) => out.push_str(values.get(field)?),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn templates() -> Result<Vec<Template>, RenderError> {
        Catalog::embedded().templates()
    }

    fn template(id: &str) -> Result<Template, RenderError> {
        Catalog::embedded().template(id)
    }

    fn render(id: &str, options: &RenderOptions<'_>) -> Result<Vec<Value>, RenderError> {
        Catalog::embedded().render(id, options)
    }

    fn run(text: &str, inputs: &[(&str, &str)]) -> Result<String, String> {
        let values = Values {
            namespace: "shop",
            domain: "app.example.com",
            cluster_issuer: "letsencrypt",
            inputs: inputs.iter().copied().collect(),
        };
        let mut out = String::new();
        execute(&parse(text)?, &values, &mut out)?;
        Ok(out)
    }

    /// A name, a template, its inputs and what it renders to.
    type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], &'a str);

    #[test]
    fn substitutes_fields() {
        let cases: &[Case<'_>] = &[
            (
                "fields",
                "ns: {{ .Namespace }} host: {{ .Domain }} by: {{ .ClusterIssuer }}",
                &[],
                "ns: shop host: app.example.com by: letsencrypt",
            ),
            (
                "input",
                "port: '{{ .Inputs.port }}'",
                &[("port", "465")],
                "port: '465'",
            ),
            (
                "input with an underscore",
                "{{.Inputs.smtp_port}}",
                &[("smtp_port", "587")],
                "587",
            ),
            ("text", "a -}} b {x}", &[], "a -}} b {x}"),
        ];
        for (name, text, inputs, expected) in cases {
            assert_eq!(run(text, inputs).as_deref(), Ok(*expected), "{name}");
        }
    }

    #[test]
    fn refuses_what_it_does_not_run() {
        for text in [
            "{{ .Values.x }}",
            "{{ printf \"%s\" .Namespace }}",
            "{{ range .Inputs }}x{{ end }}",
            "{{ if .Inputs.a }}x{{ end }}",
            "{{ eq .Inputs.a \"a\" }}",
            "{{ dnsEgress }}",
            "{{- .Namespace }}",
            "{{ .Namespace -}}",
            "{{ .Namespace | printf }}",
            "{{ .Namespace",
            "{{ .Inputs.unset }}",
        ] {
            assert!(run(text, &[]).is_err(), "{text}");
        }
    }

    /// `file`, a template with only the fields a test reads, with the others a template file
    /// must have.
    fn complete(mut file: Value) -> template::Template {
        fill(
            &mut file,
            &json!({
                "apiVersion": "catalog.zeabur.com/v1",
                "kind": "Template",
                "metadata": {
                    "name": "A",
                    "version": "1",
                    "summary": "s",
                    "locales": {},
                    "license": "MIT",
                    "homepage": "https://example.com",
                    "docs": "https://example.com",
                },
                "services": [],
                "security": {"summary": "s", "risks": []},
                "smoke": [],
            }),
        );
        let quantities = json!({"cpu": "10m", "memory": "16Mi"});
        let service = json!({
            "podSecurity": "restricted",
            "resources": {"requests": quantities, "limits": quantities},
        });
        for service_file in file["services"].as_array_mut().into_iter().flatten() {
            fill(service_file, &service);
        }
        // `get_mut`, not `file["inputs"]`, which would add `inputs: null` to a case without it.
        for input in file
            .get_mut("inputs")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            fill(input, &json!({"description": "d"}));
        }
        serde_json::from_value(file).unwrap()
    }

    /// Adds each key of `defaults` that `value` lacks, in nested objects too.
    fn fill(value: &mut Value, defaults: &Value) {
        let (Some(value), Some(defaults)) = (value.as_object_mut(), defaults.as_object()) else {
            return;
        };
        for (key, default) in defaults {
            match value.get_mut(key) {
                Some(existing) => fill(existing, default),
                None => {
                    value.insert(key.clone(), default.clone());
                }
            }
        }
    }

    #[test]
    fn refuses_duplicate_input_names_and_secret_keys() {
        let file = |inputs: [(&str, &str, &str); 2]| {
            let inputs: Vec<Value> = inputs
                .iter()
                .map(|(name, secret, key)| {
                    json!({
                        "name": name,
                        "generate": {"type": "random", "bytes": 32, "encoding": "base64url"},
                        "secret": {"name": secret, "key": key},
                        "validation": {"pattern": "x"},
                    })
                })
                .collect();
            Ok(complete(json!({ "inputs": inputs })))
        };
        let ok = file([("a", "s", "k"), ("b", "s", "l")]);
        assert!(read("t", &ok, "", "").is_ok());
        let same_name = file([("a", "s", "k"), ("a", "s", "l")]);
        assert!(read("t", &same_name, "", "").is_err());
        let same_key = file([("a", "s", "k"), ("b", "s", "k")]);
        assert!(read("t", &same_key, "", "").is_err());
    }

    #[test]
    fn an_input_that_is_not_given_takes_its_default() {
        let template = template("hermes-agent").unwrap();
        assert!(
            template
                .inputs
                .iter()
                .any(|i| i.name == "providerEndpoint" && i.default.is_some())
        );
    }

    #[test]
    fn the_api_shows_the_default_of_an_input() {
        let template = template("hermes-agent").unwrap();
        let input = template
            .inputs
            .iter()
            .find(|i| i.name == "providerEndpoint")
            .unwrap();
        let shown = serde_json::to_value(input).unwrap();
        assert_eq!(shown["default"], json!(input.default));
    }

    /// What `catalog crosscheck` records for a template: the options of its end-to-end render
    /// and the objects that the catalogue renders.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Recorded {
        namespace: String,
        domain: String,
        cluster_issuer: String,
        inputs: BTreeMap<String, String>,
        objects: Vec<Value>,
    }

    fn recorded() -> BTreeMap<String, Recorded> {
        serde_json::from_str(include_str!(concat!(
            env!("OUT_DIR"),
            "/bundle/crosscheck.json"
        )))
        .unwrap()
    }

    #[test]
    fn renders_what_the_catalogue_renders() {
        let recorded = recorded();
        for template in templates().unwrap() {
            let id = &template.id;
            let want = recorded
                .get(id)
                .unwrap_or_else(|| panic!("{id}: the catalogue recorded no render"));
            let got = render(
                id,
                &RenderOptions {
                    namespace: &want.namespace,
                    domain: Some(&want.domain),
                    cluster_issuer: Some(&want.cluster_issuer),
                    inputs: &want.inputs,
                },
            )
            .unwrap_or_else(|e| panic!("{id}: {e}"));
            assert_eq!(got, want.objects, "{id}");
        }
    }

    #[test]
    fn every_template_renders_into_its_namespace_with_its_labels_and_keeps_its_traffic_to_itself() {
        let recorded = recorded();
        for template in &templates().unwrap() {
            let inputs = recorded[&template.id].inputs.clone();
            let objects = render(
                &template.id,
                &RenderOptions {
                    namespace: "shop",
                    domain: Some("app.example.com"),
                    cluster_issuer: Some("letsencrypt"),
                    inputs: &inputs,
                },
            )
            .unwrap_or_else(|e| panic!("{}: {e}", template.id));
            assert!(!objects.is_empty(), "{}", template.id);
            for object in &objects {
                assert_eq!(
                    object.pointer("/metadata/namespace"),
                    Some(&Value::from("shop")),
                    "{}: {object}",
                    template.id
                );
                // `kubectl delete -l app.kubernetes.io/instance=<id>` finds every object.
                for (key, value) in &template.labels {
                    assert_eq!(
                        object.pointer("/metadata/labels").and_then(|l| l.get(key)),
                        Some(&Value::from(value.as_str())),
                        "{}: {object}",
                        template.id
                    );
                }
                // Every NetworkPolicy selects the template's own pods, so other services of the
                // namespace keep their traffic.
                if object["kind"] == "NetworkPolicy" {
                    assert_eq!(
                        object.pointer(
                            "/spec/podSelector/matchLabels/templates.zeabur.com~1template"
                        ),
                        Some(&Value::from(template.id.as_str())),
                        "{}: {object}",
                        template.id
                    );
                }
            }
        }
    }

    #[test]
    fn refuses_an_unknown_template_and_a_domain_that_ends_the_yaml_string() {
        let miniflux = template("miniflux").unwrap();
        assert!(miniflux.needs_domain && miniflux.needs_cluster_issuer);
        let ok = BTreeMap::new();
        let options = RenderOptions {
            namespace: "shop",
            domain: Some("rss.example.com"),
            cluster_issuer: Some("letsencrypt"),
            inputs: &ok,
        };
        assert!(render("miniflux", &options).is_ok());
        let cases: &[(&str, RenderOptions<'_>, &str)] = &[
            ("no such template", options, "unknown_template"),
            (
                "a domain that ends the YAML string",
                RenderOptions {
                    domain: Some("a.example.com'\nkind: Secret"),
                    ..options
                },
                "invalid_domain",
            ),
        ];
        assert_codes("miniflux", cases);
    }

    /// Each case renders `template`, or a template that does not exist, and fails with its code.
    fn assert_codes(template: &str, cases: &[(&str, RenderOptions<'_>, &str)]) {
        for (name, options, code) in cases {
            let id = if *name == "no such template" {
                "ghost-blog"
            } else {
                template
            };
            assert_eq!(
                render(id, options).map(|_| ()).map_err(|e| e.code()),
                Err(*code),
                "{name}"
            );
        }
    }

    /// The case code of a refused render, with the input it names.
    fn case_error(error: &RenderError) -> Value {
        let (code, input) = match error {
            RenderError::Namespace(_) => ("invalid-namespace", None),
            RenderError::Domain(_) => ("invalid-domain", None),
            RenderError::ClusterIssuer(_) => ("invalid-cluster-issuer", None),
            RenderError::NoDomain => ("needs-domain", None),
            RenderError::NoClusterIssuer => ("needs-cluster-issuer", None),
            RenderError::Generated(input) => ("generated-input", Some(input)),
            RenderError::Missing(input) => ("missing-input", Some(input)),
            RenderError::Pattern(input) => ("pattern", Some(input)),
            RenderError::UnknownInput(input) => ("unknown-input", Some(input)),
            RenderError::UnknownTemplate(_) | RenderError::Broken { .. } => {
                return json!({"unexpected": error.to_string()});
            }
        };
        input.map_or_else(
            || json!({"code": code}),
            |input| json!({"code": code, "input": input}),
        )
    }

    /// Runs each render case of the catalogue's `conformance/template/`.
    #[test]
    fn renders_as_the_catalogue_cases_want() {
        const CASES: &str = concat!(env!("ZEABUR_CATALOG"), "/conformance/template");
        let mut ran = false;
        for entry in std::fs::read_dir(CASES).unwrap() {
            let path = entry.unwrap().path();
            let case: Value =
                serde_saphyr::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let Some(manifests) = case["manifests"].as_str() else {
                continue;
            };
            ran = true;
            let id = case["id"].as_str().unwrap();
            let file = complete(case["template"].clone());
            let options = &case["options"];
            let inputs: BTreeMap<String, String> =
                serde_json::from_value(options["inputs"].clone()).unwrap_or_default();
            let source = Source {
                file: Ok(file),
                manifests: Cow::Owned(manifests.to_owned()),
                revision: String::new(),
            };
            let got = render_source(
                id,
                &source,
                &RenderOptions {
                    namespace: options["namespace"].as_str().unwrap(),
                    domain: options["domain"].as_str(),
                    cluster_issuer: options["clusterIssuer"].as_str(),
                    inputs: &inputs,
                },
            );
            let got = match got {
                Ok(objects) => json!({"objects": objects}),
                Err(error) => json!({"error": case_error(&error)}),
            };
            assert_eq!(got, case["want"], "{}", path.display());
        }
        assert!(ran, "no render cases in {CASES}");
    }

    #[test]
    fn a_template_carries_the_risks_its_catalogue_names() {
        let ghost = template("ghost").unwrap();
        assert!(
            ghost
                .risks
                .iter()
                .any(|r| r.risk.contains("first visitor") && !r.mitigation.is_empty())
        );
    }

    #[test]
    fn a_template_carries_its_security_words_in_other_languages() {
        let ghost = template("ghost").unwrap();
        for lang in ["zh-TW", "zh-CN"] {
            assert_ne!(ghost.summary_locales[lang], "");
            for risk in &ghost.risks {
                let words = &risk.locales[lang];
                assert_ne!(words.risk, "");
                assert_ne!(words.mitigation, "");
            }
        }
    }

    #[test]
    fn every_template_has_a_tagline_in_each_language() {
        for template in templates().unwrap() {
            let id = &template.id;
            for lang in ["zh-TW", "zh-CN"] {
                let tagline = template.tagline_locales.get(lang).map(String::as_str);
                assert!(tagline.is_some_and(|t| !t.is_empty()), "{id} {lang}");
            }
        }
    }

    #[test]
    fn a_template_links_the_first_https_documentation_of_its_objects() {
        let file = include_str!("../tests/catalog-api/miniflux/template.yaml");
        let read = |manifests: &'static str| {
            Source {
                file: serde_saphyr::from_str(file).map_err(|e| e.to_string()),
                manifests: Cow::Borrowed(manifests),
                revision: String::new(),
            }
            .read("miniflux")
            .unwrap()
            .documentation
        };
        let documented = "apiVersion: v1
kind: Service
metadata:
  name: plain
  namespace: {{ .Namespace }}
  annotations: {org.opencontainers.image.documentation: 'http://example.test/'}
---
apiVersion: apps/v1
kind: Deployment
metadata:
  name: miniflux
  namespace: {{ .Namespace }}
  annotations:
    org.opencontainers.image.documentation: https://oss.zeabur.com/catalog/templates/miniflux/
";
        assert_eq!(
            read(documented).as_deref(),
            Some("https://oss.zeabur.com/catalog/templates/miniflux/")
        );
        assert_eq!(
            read("apiVersion: v1\nkind: Service\nmetadata: {name: plain}\n"),
            None
        );
    }

    #[test]
    fn a_template_without_a_domain_needs_none() {
        let pages = template("error-pages").unwrap();
        assert!(!pages.needs_domain && !pages.needs_cluster_issuer);
        let none = BTreeMap::new();
        let objects = render(
            "error-pages",
            &RenderOptions {
                namespace: "shop",
                domain: None,
                cluster_issuer: None,
                inputs: &none,
            },
        )
        .unwrap();
        assert!(objects.iter().any(|o| o["kind"] == "Deployment"));
    }

    /// Zeabur Catalog's API from its v0.6.1 release (`api-v1.tar.gz`): `catalog.json`, two
    /// template files, and the two files of Miniflux they were made from, at the same commit.
    const INDEX: &str = include_str!("../tests/api/catalog.json");
    const MINIFLUX: &str = include_str!("../tests/catalog-api/v1/templates/miniflux.json");
    const OLLAMA: &str = include_str!("../tests/catalog-api/v1/templates/ollama.json");

    #[test]
    fn a_template_from_the_api_reads_and_renders_as_its_files_do() {
        let file = include_str!("../tests/catalog-api/miniflux/template.yaml");
        let manifests = include_str!("../tests/catalog-api/miniflux/manifests.yaml");
        let written = Source {
            file: serde_saphyr::from_str(file).map_err(|e| e.to_string()),
            manifests: Cow::Borrowed(manifests),
            revision: source_digest(file, manifests),
        };
        let fetched = read_fetched("miniflux", MINIFLUX.as_bytes()).unwrap();
        assert_eq!(fetched.read("miniflux"), written.read("miniflux"));
        let index = crate::api::index(INDEX.as_bytes()).unwrap();
        let listed = index.templates.iter().find(|t| t.id == "miniflux").unwrap();
        assert_eq!(written.revision, listed.source_digest);

        let inputs = BTreeMap::new();
        let options = RenderOptions {
            namespace: "shop",
            domain: Some("rss.example.com"),
            cluster_issuer: Some("letsencrypt"),
            inputs: &inputs,
        };
        assert_eq!(
            render_source("miniflux", &fetched, &options).unwrap(),
            render_source("miniflux", &written, &options).unwrap()
        );
    }

    /// The `sourceDigest` that `templates/<id>.json` names.
    fn digest(file: &str) -> String {
        serde_json::from_str::<TemplateFile>(file)
            .unwrap()
            .source_digest
    }

    fn listed(entries: &[(&str, &str)]) -> Vec<Entry> {
        entries
            .iter()
            .map(|(id, digest)| Entry {
                id: (*id).to_owned(),
                source_digest: (*digest).to_owned(),
            })
            .collect()
    }

    #[test]
    fn only_a_listed_template_with_another_revision_is_fetched() {
        let embedded = Catalog::embedded();
        let ghost = embedded.template("ghost").unwrap().revision;
        let index = listed(&[
            ("ghost", &ghost),
            ("ollama", "h1:newer"),
            ("brand-new", "h1:new"),
            ("../catalog.json", "h1:x"),
        ]);
        let stale: Vec<&str> = embedded.stale(&index).collect();
        assert_eq!(stale, ["ollama", "brand-new"]);
    }

    #[test]
    fn the_listed_templates_are_offered_and_a_bad_file_keeps_the_one_offered() {
        let embedded = Catalog::embedded();
        let revision = |id: &str| embedded.template(id).unwrap().revision;
        let index = listed(&[
            ("ollama", &digest(OLLAMA)),
            ("miniflux", &digest(MINIFLUX)),
            ("ghost", "h1:newer"),
            ("error-pages", &revision("error-pages")),
            ("brand-new", "h1:new"),
        ]);
        let unknown = MINIFLUX.replace(
            r#""component": "traefik""#,
            r#""component": "not-in-zeabur""#,
        );
        let files = BTreeMap::from([
            ("ollama".to_owned(), OLLAMA.as_bytes().to_vec()),
            ("miniflux".to_owned(), unknown.into_bytes()),
            ("ghost".to_owned(), b"{".to_vec()),
            ("brand-new".to_owned(), OLLAMA.as_bytes().to_vec()),
        ]);
        let (catalog, dropped) = embedded.updated(&index, &files);

        let ollama: TemplateFile = serde_json::from_str(OLLAMA).unwrap();
        assert_eq!(
            catalog.template("ollama").unwrap().revision,
            ollama.source_digest
        );
        for id in ["miniflux", "ghost", "error-pages"] {
            assert_eq!(catalog.template(id), embedded.template(id), "{id}");
        }
        for id in ["brand-new", "hermes-agent"] {
            assert_eq!(
                catalog.template(id).map_err(|e| e.code()),
                Err("unknown_template"),
                "{id}"
            );
        }
        let dropped: BTreeSet<&str> = dropped.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(dropped, BTreeSet::from(["miniflux", "ghost", "brand-new"]));
        assert!(catalog.templates().is_ok());
    }

    #[test]
    fn a_fetched_template_that_needs_components_this_build_carries_is_offered() {
        let embedded = Catalog::embedded();
        let index = listed(&[("miniflux", &digest(MINIFLUX))]);
        let files = BTreeMap::from([("miniflux".to_owned(), MINIFLUX.as_bytes().to_vec())]);
        let (catalog, dropped) = embedded.updated(&index, &files);

        assert_eq!(dropped, []);
        let miniflux: TemplateFile = serde_json::from_str(MINIFLUX).unwrap();
        assert_eq!(
            catalog.template("miniflux").unwrap().revision,
            miniflux.source_digest
        );
    }

    #[test]
    fn a_fetched_template_that_needs_a_component_this_build_lacks_keeps_the_one_offered() {
        let embedded = Catalog::embedded();
        let unknown = MINIFLUX.replace(r#""cloudnative-pg""#, r#""not-in-this-build""#);
        let index = listed(&[("miniflux", &digest(MINIFLUX))]);
        let files = BTreeMap::from([("miniflux".to_owned(), unknown.into_bytes())]);
        let (catalog, dropped) = embedded.updated(&index, &files);

        assert_eq!(dropped.len(), 1, "{dropped:?}");
        assert!(
            dropped[0].reason.contains("not-in-this-build"),
            "{dropped:?}"
        );
        assert_eq!(
            catalog.template("miniflux").unwrap().revision,
            embedded.template("miniflux").unwrap().revision
        );
    }

    #[test]
    fn a_fetched_file_of_another_revision_than_listed_keeps_the_one_offered() {
        let embedded = Catalog::embedded();
        let older = OLLAMA.replacen(r#""sourceDigest": ""#, r#""sourceDigest": "h1:older-"#, 1);
        let index = listed(&[("ollama", "h1:newer-than-the-file")]);
        let files = BTreeMap::from([("ollama".to_owned(), older.into_bytes())]);
        let (catalog, dropped) = embedded.updated(&index, &files);

        assert_eq!(dropped.len(), 1, "{dropped:?}");
        assert!(
            dropped[0].reason.contains("h1:newer-than-the-file"),
            "{dropped:?}"
        );
        assert_eq!(catalog.template("ollama"), embedded.template("ollama"));
    }

    fn export(id: &str, inputs: &[(&str, &str)]) -> Result<Vec<Value>, RenderError> {
        let inputs = inputs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        Catalog::embedded().export(
            id,
            &RenderOptions {
                namespace: "shop",
                domain: None,
                cluster_issuer: None,
                inputs: &inputs,
            },
        )
    }

    #[test]
    fn an_export_writes_placeholders_for_what_is_missing() {
        let objects = export("wordpress", &[]).unwrap();
        let text = serde_saphyr::to_string(&objects).unwrap();
        for placeholder in ["<adminEmail>", "<domain>", "<clusterIssuer>"] {
            assert!(text.contains(placeholder), "{placeholder} in {text}");
        }
        assert!(
            objects
                .iter()
                .all(|o| o.pointer("/metadata/namespace") == Some(&json!("shop")))
        );
        let given = export("wordpress", &[("adminEmail", "me@example.com")]).unwrap();
        let text = serde_saphyr::to_string(&given).unwrap();
        assert!(!text.contains("<adminEmail>"), "{text}");
        assert!(text.contains("me@example.com"), "{text}");
    }

    #[test]
    fn every_template_exports_with_nothing_given() {
        for template in templates().unwrap() {
            let objects = export(&template.id, &[]).unwrap();
            assert!(!objects.is_empty(), "{}", template.id);
        }
    }

    #[test]
    fn an_export_generates_the_secrets_of_generated_inputs() {
        let secrets = |objects: &[Value]| -> Vec<Value> {
            objects
                .iter()
                .filter(|o| o["kind"] == "Secret" && o["stringData"].is_object())
                .cloned()
                .collect()
        };
        let first = export("miniflux", &[]).unwrap();
        let [secret] = secrets(&first).try_into().unwrap();
        assert_eq!(secret["metadata"]["name"], "miniflux-secrets");
        assert_eq!(
            secret["metadata"]["labels"]["templates.zeabur.com/template"],
            "miniflux"
        );
        let password = secret["stringData"]["admin-password"].as_str().unwrap();
        assert_eq!(password.len(), 43, "32 bytes in unpadded base64url");
        let again = export("miniflux", &[]).unwrap();
        assert_ne!(
            secrets(&again),
            secrets(&first),
            "each export makes new values"
        );
    }

    #[test]
    fn an_export_refuses_what_a_deploy_refuses() {
        assert_eq!(
            export("nope", &[]),
            Err(RenderError::UnknownTemplate("nope".to_owned()))
        );
        assert_eq!(
            export("wordpress", &[("adminEmail", "nope")]),
            Err(RenderError::Pattern("adminEmail".to_owned()))
        );
        assert_eq!(
            export("miniflux", &[("adminPassword", "x")]),
            Err(RenderError::Generated("adminPassword".to_owned()))
        );
    }
}
