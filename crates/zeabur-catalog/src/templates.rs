//! The templates of Zeabur Catalog: what each one asks for, and its objects for one namespace.
//!
//! Rendering follows [the catalogue's rules for clients][template-clients], and the tests run the
//! catalogue's cases in `conformance/template/`. `manifests.yaml` is plain Kubernetes YAML. Each
//! given input patches the objects ([`input::apply`]), and every object goes in the namespace with
//! the template's labels.
//!
//! [template-clients]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/template-clients.mdx

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use zeabur_catalog_format::api::{Environment, TemplateFile};
use zeabur_catalog_format::common::{self as format, Generate};
use zeabur_catalog_format::input::{
    self, ApplyError, Input, ItemFormat, ItemType, Scalar, ValueProblem, ValueType,
};
use zeabur_catalog_format::template;
use zeabur_kube::k8s_openapi::api::core::v1::Secret;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_model::WorkloadRef;
use zeabur_model::adapters::documentation as documentation_of;
use zeabur_model::adapters::operators::{Engine, database_engine};
use zeabur_model::kernel::dns::is_dns_label;

use crate::api::Snapshot;
use crate::measured::{self, IdleUse};

mod shown;

pub use shown::{SignIn, main_workload, sign_in};

/// The input that holds the domain a template routes. A deploy gives it as `domain`.
pub const DOMAIN_INPUT: &str = "domain";
/// The input that holds the cert-manager `ClusterIssuer`. Zeabur gives its own.
pub const CLUSTER_ISSUER_INPUT: &str = "clusterIssuer";

/// The labels on every object of an install: its instance and the template's id.
pub use zeabur_catalog_engine::template::{INSTANCE_LABEL, TEMPLATE_LABEL};

/// The annotation on every object of an install with the template's `revision` it was rendered
/// from.
pub const REVISION_ANNOTATION: &str = "templates.zeabur.com/revision";
/// The annotation on every object of an install with the inputs a person gave, as a JSON object
/// by name. A generated value stays in its Secret, and the `clusterIssuer` is Zeabur's setting.
pub const INPUTS_ANNOTATION: &str = "templates.zeabur.com/inputs";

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
    /// The labels of an install without a `name` input: `app.kubernetes.io/instance` and
    /// `templates.zeabur.com/template` (its id) and `app.kubernetes.io/version`. An install's own
    /// labels are in [`Rendered::labels`].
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
    /// The workload that takes the name a person gives an install ([`main_workload`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main: Option<WorkloadRef>,
    /// What a person gives or Zeabur generates at apply, without the domain and the
    /// `ClusterIssuer` ([`Template::needs_domain`], [`Template::needs_cluster_issuer`]).
    pub inputs: Vec<TemplateInput>,
    /// The blocks of the deploy form, in order, after the inputs without a group.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<TemplateGroup>,
    /// What to know before deploying it, in one paragraph, in English. Empty when the template
    /// has none.
    pub summary: String,
    /// The summary in other languages (`zh-TW`, `zh-CN`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub summary_locales: BTreeMap<String, String>,
    /// What to know before deploying it, and how to contain each risk. In English, with the
    /// other languages in `locales`.
    pub risks: Vec<TemplateRisk>,
    /// It has the input `domain`: a deploy gives the domain it routes.
    pub needs_domain: bool,
    /// It has the input `clusterIssuer`: a deploy needs the cluster's issuer.
    pub needs_cluster_issuer: bool,
    /// The CPU architectures of the nodes it runs on, as the node label `kubernetes.io/arch`
    /// names them. Empty means every architecture.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub architectures: Vec<String>,
}

/// A service of a template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TemplateService {
    /// The name of its workload or database object.
    pub name: String,
    /// What it stores data with, when it is a database or object storage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<Engine>,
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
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
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub locales: BTreeMap<String, InputLocale>,
    /// The `name` of the group the form shows it in; absent for the first block.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// A deploy must give it.
    pub required: bool,
    /// What a value is.
    pub schema: InputSchema,
    /// For a generated input: how to make the value. The value goes into `secret`, and a deploy
    /// never gives it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generate: Option<Generated>,
    /// The Secret key that holds a generated value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret: Option<SecretKey>,
    /// The value is the name of a Secret in the project that the objects read: a patch replaces
    /// a `secretKeyRef` name or a secret volume's `secretName` with it. A form offers the
    /// project's Secrets that hold its `secretKeys`, or makes a new one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub names_secret: bool,
    /// For an input that names a Secret: the keys the objects read from it, sorted. Empty when
    /// they read the whole Secret, as a volume without `items` does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secret_keys: Vec<String>,
}

impl From<Input> for TemplateInput {
    /// The input as a form shows it: not generated, and not naming a Secret.
    fn from(input: Input) -> Self {
        Self {
            name: input.name,
            description: input.description.trim().to_owned(),
            label: input.label,
            locales: input
                .locales
                .into_iter()
                .map(|(lang, l)| (lang, l.into()))
                .collect(),
            group: input.group,
            required: input.required,
            schema: input.schema.into(),
            generate: None,
            secret: input.secret_ref.map(|s| SecretKey {
                name: s.name,
                key: s.key,
            }),
            names_secret: false,
            secret_keys: Vec::new(),
        }
    }
}

/// The JSON Schema of an input's value, with the keywords the catalogue uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InputSchema {
    /// The JSON type.
    #[serde(rename = "type")]
    pub kind: InputType,
    /// What each item of an array is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<InputItems>,
    /// The values it may take, in the order a form lists them.
    #[serde(rename = "enum", skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<InputScalar>>,
    /// A regular expression a string matches (RE2 syntax, not anchored).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// The most characters a string has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_length: Option<u32>,
    /// The smallest integer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum: Option<i64>,
    /// The largest integer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum: Option<i64>,
    /// The value the objects hold when a deploy gives none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<InputValue>,
}

/// The JSON type of an input's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum InputType {
    /// A string.
    String,
    /// An integer.
    Integer,
    /// `true` or `false`.
    Boolean,
    /// A list of values.
    Array,
}

/// The JSON Schema of an item of an input's list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InputItems {
    /// The JSON type.
    #[serde(rename = "type")]
    pub kind: InputItemType,
    /// What a string is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<InputItemFormat>,
    /// A regular expression each string matches, as `pattern` of the input.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
}

/// The JSON type of an item of an input's list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum InputItemType {
    /// A string.
    String,
    /// An integer.
    Integer,
    /// `true` or `false`.
    Boolean,
}

/// What a string in an input's list is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum InputItemFormat {
    /// The name of a namespace; the form is a project picker.
    Namespace,
}

/// The value of an input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum InputValue {
    /// One value.
    Scalar(InputScalar),
    /// The items of a list.
    List(Vec<InputScalar>),
}

/// A string, an integer or a boolean.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum InputScalar {
    /// `true` or `false`.
    Boolean(bool),
    /// An integer.
    Integer(i64),
    /// A string.
    String(String),
}

impl From<input::InputValue> for InputValue {
    fn from(value: input::InputValue) -> Self {
        match value {
            input::InputValue::Scalar(value) => Self::Scalar(value.into()),
            input::InputValue::List(items) => {
                Self::List(items.into_iter().map(InputScalar::from).collect())
            }
        }
    }
}

impl From<input::ItemSchema> for InputItems {
    fn from(schema: input::ItemSchema) -> Self {
        Self {
            kind: match schema.kind {
                ItemType::String => InputItemType::String,
                ItemType::Integer => InputItemType::Integer,
                ItemType::Boolean => InputItemType::Boolean,
            },
            format: schema.format.map(|format| match format {
                ItemFormat::Namespace => InputItemFormat::Namespace,
            }),
            pattern: schema.pattern,
        }
    }
}

impl From<Scalar> for InputScalar {
    fn from(value: Scalar) -> Self {
        match value {
            Scalar::Boolean(b) => Self::Boolean(b),
            Scalar::Integer(i) => Self::Integer(i),
            Scalar::String(s) => Self::String(s),
        }
    }
}

impl From<input::ValueSchema> for InputSchema {
    fn from(schema: input::ValueSchema) -> Self {
        Self {
            kind: match schema.kind {
                ValueType::String => InputType::String,
                ValueType::Integer => InputType::Integer,
                ValueType::Boolean => InputType::Boolean,
                ValueType::Array => InputType::Array,
            },
            items: schema.items.map(InputItems::from),
            choices: schema
                .choices
                .map(|c| c.into_iter().map(InputScalar::from).collect()),
            pattern: schema.pattern,
            max_length: schema.max_length,
            minimum: schema.minimum,
            maximum: schema.maximum,
            default: schema.default.map(InputValue::from),
        }
    }
}

/// A block of a template's deploy form: the inputs whose `group` names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TemplateGroup {
    /// Its name (`email`).
    pub name: String,
    /// The block's title, in English.
    pub label: String,
    /// What its inputs set, in English.
    pub description: String,
    /// The label and description in other languages (`zh-TW`, `zh-CN`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub locales: BTreeMap<String, InputLocale>,
}

/// An input's words in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct InputLocale {
    /// A short name for the field.
    pub label: String,
    /// What to give.
    pub description: String,
}

impl From<input::InputLocale> for InputLocale {
    fn from(words: input::InputLocale) -> Self {
        Self {
            label: words.label,
            description: words.description.trim().to_owned(),
        }
    }
}

/// How to make a generated value: random bytes, then encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Generated {
    /// How many random bytes, 12 to 64.
    pub bytes: u8,
    /// How to encode them.
    pub encoding: Encoding,
}

impl Template {
    /// The annotations of every object of an install given `inputs`: its revision and the inputs
    /// a person gave, so an upgrade renders the template again with the same values.
    #[must_use]
    pub fn annotations(&self, inputs: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        let given: BTreeMap<&str, &str> = inputs
            .iter()
            .filter(|(name, value)| *name != CLUSTER_ISSUER_INPUT && !value.is_empty())
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        BTreeMap::from([
            (REVISION_ANNOTATION.to_owned(), self.revision.clone()),
            (
                INPUTS_ANNOTATION.to_owned(),
                serde_json::to_string(&given).unwrap_or_default(),
            ),
        ])
    }
}

impl Generated {
    /// A new value: `bytes` random bytes in the encoding.
    ///
    /// # Errors
    ///
    /// When the system random number generator fails.
    pub fn make(self) -> Result<String, String> {
        let encoding = match self.encoding {
            Encoding::Base64url => format::Encoding::Base64url,
            Encoding::Hex => format::Encoding::Hex,
        };
        zeabur_catalog_engine::inputs::random(self.bytes, encoding, crate::zeabur::fill_random)
    }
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
    /// The values of the inputs that are not generated, as a form or a command line writes
    /// them, `domain` and `clusterIssuer` included. An empty value is no value.
    pub inputs: &'a BTreeMap<String, String>,
}

/// What a template renders for one install.
#[expect(
    clippy::disallowed_types,
    reason = "templates render objects of any kind"
)]
#[derive(Debug)]
pub struct Rendered {
    /// The objects, in the order of the template's `manifests.yaml`. They are the template
    /// author's YAML of any kind, so they stay untyped, an edge.
    pub objects: Vec<Value>,
    /// The labels of every object and of each generated Secret. `app.kubernetes.io/instance` is
    /// the input `name` when it is given.
    pub labels: BTreeMap<String, String>,
    /// The generated inputs, by the name their Secret has once the inputs apply, then by key.
    pub secrets: BTreeMap<String, BTreeMap<String, Generated>>,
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
    /// The template asks for certificates and the cluster has no issuer.
    #[error(
        "This template asks cert-manager for certificates, and Zeabur has no ClusterIssuer set."
    )]
    NoClusterIssuer,
    /// A generated input was given.
    #[error("The input {0} is generated into a Secret; do not give it.")]
    Generated(String),
    /// A required input is missing.
    #[error("The input {0} is required.")]
    Missing(String),
    /// A value does not fit the input's schema.
    #[error("The value of {input} is wrong: {problem}.")]
    Invalid {
        /// The input.
        input: String,
        /// What is wrong.
        problem: ValueProblem,
    },
    /// The template has no such input.
    #[error("The template has no input {0}.")]
    UnknownInput(String),
    /// The template does not read, or its inputs do not patch its objects.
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
            Self::NoClusterIssuer => "cluster_issuer_required",
            Self::Generated(_) => "input_generated",
            Self::Missing(_) => "input_required",
            Self::Invalid { .. } => "input_invalid",
            Self::UnknownInput(_) => "input_unknown",
            Self::Broken { .. } => "template_broken",
        }
    }

    /// The template is wrong, not the request.
    #[must_use]
    pub const fn is_internal(&self) -> bool {
        matches!(self, Self::Broken { .. })
    }

    /// The input it names.
    #[must_use]
    pub fn input(&self) -> Option<&str> {
        match self {
            Self::NoDomain => Some(DOMAIN_INPUT),
            Self::NoClusterIssuer => Some(CLUSTER_ISSUER_INPUT),
            Self::Generated(input)
            | Self::Missing(input)
            | Self::Invalid { input, .. }
            | Self::UnknownInput(input) => Some(input),
            Self::UnknownTemplate(_) | Self::Namespace(_) | Self::Broken { .. } => None,
        }
    }

    fn of_apply(template: &str, error: ApplyError) -> Self {
        match error {
            ApplyError::Missing(input) if input == DOMAIN_INPUT => Self::NoDomain,
            ApplyError::Missing(input) if input == CLUSTER_ISSUER_INPUT => Self::NoClusterIssuer,
            ApplyError::Missing(input) => Self::Missing(input),
            ApplyError::Generated(input) => Self::Generated(input),
            ApplyError::Unknown(input) => Self::UnknownInput(input),
            ApplyError::Value { input, problem } => Self::Invalid { input, problem },
            error @ (ApplyError::NoTarget(_)
            | ApplyError::Target { .. }
            | ApplyError::Patch { .. }) => Self::Broken {
                template: template.to_owned(),
                detail: error.to_string(),
            },
        }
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

/// The templates Zeabur offers: those of the catalog snapshot it read ([`Catalog::new`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    sources: BTreeMap<String, Source>,
}

/// A template's `template.yaml` (or why it does not read), its `manifests.yaml`, its revision and
/// its measured runs.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Source {
    file: Result<template::Published, String>,
    manifests: String,
    revision: String,
    measurements: Vec<Environment>,
}

impl From<TemplateFile> for Source {
    fn from(file: TemplateFile) -> Self {
        Self {
            file: Ok(file.template),
            manifests: file.manifests,
            revision: file.source_digest,
            measurements: file.measurements,
        }
    }
}

/// A template the catalog lists that Zeabur does not offer, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dropped {
    /// The template's id.
    pub id: String,
    /// Why it is not offered.
    pub reason: String,
}

impl Catalog {
    /// The templates of `snapshot`. A template is dropped when its file does not decode, when it
    /// does not read, or when it requires a component the snapshot does not have.
    #[must_use]
    pub fn new(snapshot: &Snapshot) -> (Self, Vec<Dropped>) {
        let mut dropped: Vec<Dropped> = snapshot
            .template_problems
            .iter()
            .map(|(id, reason)| Dropped {
                id: id.clone(),
                reason: reason.clone(),
            })
            .collect();
        let mut sources = BTreeMap::new();
        for (id, file) in &snapshot.templates {
            match offerable(id, Source::from(file.clone()), snapshot) {
                Ok(source) => {
                    sources.insert(id.clone(), source);
                }
                Err(reason) => dropped.push(Dropped {
                    id: id.clone(),
                    reason,
                }),
            }
        }
        (Self { sources }, dropped)
    }

    /// The id of the template `id` as the catalog spells it; `None` for one it does not offer.
    #[must_use]
    pub fn id(&self, id: &str) -> Option<&str> {
        self.sources.get_key_value(id).map(|(id, _)| id.as_str())
    }

    /// What the template `id` uses when idle, as the catalog measured it; `None` when it has no
    /// measurement.
    #[must_use]
    pub fn idle(&self, id: &str) -> Option<IdleUse> {
        measured::idle(&self.sources.get(id)?.measurements)
    }

    /// The templates Zeabur can deploy, sorted by id. A template with an input this build cannot
    /// generate is left out.
    ///
    /// # Errors
    ///
    /// When a template does not read; [`Catalog::new`] offers only templates that read.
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

    /// What the template `id` renders for `options`.
    ///
    /// # Errors
    ///
    /// When the catalogue does not have the template, when `options` fail the catalogue's
    /// checks, or when the template does not read.
    pub fn render(&self, id: &str, options: &RenderOptions<'_>) -> Result<Rendered, RenderError> {
        render_source(id, self.find(id)?, options)
    }

    /// What deploying `id` writes, as the web interface sends it: a Secret with fresh random
    /// values for each name the generated inputs share, then the objects [`Catalog::render`]
    /// makes, each with the install's annotations ([`Template::annotations`]). Each call
    /// generates new values.
    ///
    /// # Errors
    ///
    /// As [`Catalog::render`], and when the system random number generator fails.
    #[expect(
        clippy::disallowed_types,
        reason = "templates render objects of any kind"
    )]
    pub fn export(&self, id: &str, options: &RenderOptions<'_>) -> Result<Vec<Value>, RenderError> {
        let rendered = self.render(id, options)?;
        let template = self.template(id)?;
        let mut secrets = generated_secrets(id, &rendered, options.namespace)?;
        secrets.extend(rendered.objects);
        let annotations = template.annotations(options.inputs);
        for object in &mut secrets {
            annotate(object, &annotations);
        }
        Ok(secrets)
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

/// `source`, once it reads and needs only components `snapshot` has.
fn offerable(id: &str, source: Source, snapshot: &Snapshot) -> Result<Source, String> {
    let template = source.read(id).map_err(|e| e.to_string())?;
    for wanted in &template.requires {
        if !has(snapshot, wanted) {
            let (Reference::Capability(name) | Reference::Component(name)) = wanted;
            return Err(format!(
                "it requires {name}, which the catalog does not have"
            ));
        }
    }
    Ok(source)
}

/// Whether `snapshot` has a component `wanted` names.
fn has(snapshot: &Snapshot, wanted: &Reference) -> bool {
    snapshot.components.values().any(|c| match wanted {
        Reference::Capability(name) => c.declaration.capability() == Some(name.as_str()),
        Reference::Component(name) => c.id == *name,
    })
}

#[expect(clippy::too_many_lines, reason = "one pass over the file's parts")]
fn read(
    id: &str,
    file: &Result<template::Published, String>,
    manifests: &str,
    revision: &str,
) -> Result<Template, RenderError> {
    let broken = |detail: String| RenderError::Broken {
        template: id.to_owned(),
        detail,
    };
    let template::Published {
        template: file,
        services,
    } = file.as_ref().map_err(|e| broken(e.clone()))?.clone();
    let manifest_objects = objects(manifests).map_err(broken)?;
    let documentation = documentation(&manifest_objects);
    let needs = |name: &str| file.inputs.iter().any(|i| i.name == name);
    let (needs_domain, needs_cluster_issuer) = (needs(DOMAIN_INPUT), needs(CLUSTER_ISSUER_INPUT));
    let mut names = BTreeSet::new();
    let mut secrets = BTreeSet::new();
    for input in &file.inputs {
        if !names.insert(input.name.as_str()) {
            return Err(broken(format!("duplicate input {}", input.name)));
        }
        if let Some(secret) = &input.secret_ref
            && !secrets.insert((secret.name.as_str(), secret.key.as_str()))
        {
            return Err(broken(format!(
                "duplicate Secret key {}/{}",
                secret.name, secret.key
            )));
        }
    }
    let labels = zeabur_catalog_engine::template::labels(id, &file, &BTreeMap::new());
    let inputs = file
        .inputs
        .into_iter()
        .filter(|i| i.name != DOMAIN_INPUT && i.name != CLUSTER_ISSUER_INPUT)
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
            let secret_keys = secret_keys(&input, &manifest_objects);
            Ok(TemplateInput {
                names_secret: secret_keys.is_some(),
                secret_keys: secret_keys.unwrap_or_default(),
                generate,
                ..TemplateInput::from(input)
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Template {
        id: id.to_owned(),
        main: main_workload(&manifest_objects, id),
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
        services: services
            .into_iter()
            .map(|s| TemplateService {
                engine: engine(&manifest_objects, &s.name),
                name: s.name,
                requests: BTreeMap::from([
                    ("cpu".to_owned(), s.resources.requests.cpu),
                    ("memory".to_owned(), s.resources.requests.memory),
                ]),
            })
            .collect(),
        inputs,
        groups: file
            .groups
            .into_iter()
            .map(|g| TemplateGroup {
                name: g.name,
                label: g.label,
                description: g.description.trim().to_owned(),
                locales: g
                    .locales
                    .into_iter()
                    .map(|(lang, l)| (lang, l.into()))
                    .collect(),
            })
            .collect(),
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
        needs_domain,
        needs_cluster_issuer,
        architectures: file
            .architectures
            .iter()
            .map(|a| a.as_str().to_owned())
            .collect(),
    })
}

/// For an input whose value names a Secret, the keys `objects` read from it, sorted; `None` for
/// any other input. Its value names a Secret when a patch replaces, with exactly `$value`, a
/// `valueFrom.secretKeyRef.name` (the key is the `key` next to it) or a volume's
/// `secret.secretName` (the keys are those of its `items`).
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "templates render objects of any kind"
)]
fn secret_keys(input: &Input, objects: &[Value]) -> Option<Vec<String>> {
    let mut named = false;
    let mut keys = BTreeSet::new();
    for patch in &input.patches {
        let object = (patch.target.as_ref())
            .and_then(|target| input::target(objects, target))
            .and_then(|i| objects.get(i));
        for operation in &patch.patch {
            let input::Operation::Replace { path, value } = operation else {
                continue;
            };
            if value.as_str() != Some(input::VALUE) {
                continue;
            }
            let read = |pointer: String| object.and_then(|o| o.pointer(&pointer));
            if let Some(reference) = path.strip_suffix("/valueFrom/secretKeyRef/name") {
                named = true;
                let key = read(format!("{reference}/valueFrom/secretKeyRef/key"));
                keys.extend(key.and_then(Value::as_str).map(str::to_owned));
            } else if let Some(volume) = secret_volume(path) {
                named = true;
                let items = read(format!("{volume}/secret/items"));
                keys.extend(
                    items
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|item| item.get("key")?.as_str().map(str::to_owned)),
                );
            }
        }
    }
    named.then(|| keys.into_iter().collect())
}

/// The volume of `path` when it is `<…>/volumes/<n>/secret/secretName`.
fn secret_volume(path: &str) -> Option<&str> {
    let volume = path.strip_suffix("/secret/secretName")?;
    let (list, index) = volume.rsplit_once('/')?;
    (list.ends_with("/volumes") && !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit()))
        .then_some(volume)
}

/// The engine of the database object `name` of `objects`; `None` for a workload.
#[expect(
    clippy::disallowed_types,
    reason = "templates render objects of any kind"
)]
fn engine(objects: &[Value], name: &str) -> Option<Engine> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Head {
        api_version: String,
        kind: String,
        metadata: ObjectMeta,
    }
    objects
        .iter()
        .filter_map(|o| Head::deserialize(o).ok())
        .filter(|o| o.metadata.name.as_deref() == Some(name))
        .find_map(|o| database_engine(o.api_version.split_once('/')?.0, &o.kind))
}

/// The first documentation URL among `objects`.
#[expect(
    clippy::disallowed_types,
    reason = "templates render objects of any kind"
)]
fn documentation(objects: &[Value]) -> Option<String> {
    #[derive(Deserialize)]
    struct Object {
        #[serde(default)]
        metadata: Metadata,
    }
    #[derive(Default, Deserialize)]
    struct Metadata {
        annotations: Option<BTreeMap<String, String>>,
    }
    objects
        .iter()
        .filter_map(|o| Object::deserialize(o).ok())
        .find_map(|o| documentation_of(o.metadata.annotations.as_ref()).map(str::to_owned))
}

/// The objects of `manifests`, as the file writes them.
#[expect(
    clippy::disallowed_types,
    reason = "templates render objects of any kind"
)]
fn objects(manifests: &str) -> Result<Vec<Value>, String> {
    let documents: Vec<Value> =
        serde_saphyr::from_multiple(manifests).map_err(|e| e.to_string())?;
    Ok(documents.into_iter().filter(|o| !o.is_null()).collect())
}

/// Adds `annotations` to the `metadata.annotations` of `object`, a rendered object of any kind.
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "templates render objects of any kind"
)]
pub fn annotate(object: &mut Value, annotations: &BTreeMap<String, String>) {
    let Some(metadata) = object.get_mut("metadata").and_then(Value::as_object_mut) else {
        return;
    };
    let Some(map) = metadata
        .entry("annotations")
        .or_insert_with(|| json!({}))
        .as_object_mut()
    else {
        return;
    };
    for (key, value) in annotations {
        map.insert(key.clone(), Value::from(value.as_str()));
    }
}

/// One Secret for each name the generated inputs of `rendered` share, with a new value for each,
/// as the web interface creates them in the plan that deploys the template `id`. Each is a typed
/// `Secret`, written as the JSON object the caller gets with the rendered ones.
#[expect(
    clippy::disallowed_types,
    reason = "templates render objects of any kind"
)]
fn generated_secrets(
    id: &str,
    rendered: &Rendered,
    namespace: &str,
) -> Result<Vec<Value>, RenderError> {
    let broken = |detail: String| RenderError::Broken {
        template: id.to_owned(),
        detail,
    };
    rendered
        .secrets
        .iter()
        .map(|(name, keys)| {
            let data = keys
                .iter()
                .map(|(key, generate)| Ok((key.clone(), generate.make()?)))
                .collect::<Result<BTreeMap<_, _>, String>>()
                .map_err(broken)?;
            serde_json::to_value(Secret {
                metadata: ObjectMeta {
                    name: Some(name.clone()),
                    namespace: Some(namespace.to_owned()),
                    labels: Some(rendered.labels.clone()),
                    ..ObjectMeta::default()
                },
                type_: Some("Opaque".to_owned()),
                string_data: Some(data),
                ..Secret::default()
            })
            .map_err(|e| broken(e.to_string()))
        })
        .collect()
}

/// What the template `id` read from `source` renders for `options`.
fn render_source(
    id: &str,
    source: &Source,
    options: &RenderOptions<'_>,
) -> Result<Rendered, RenderError> {
    let template = source.read(id)?;
    let file = &source
        .file
        .as_ref()
        .map_err(|detail| RenderError::Broken {
            template: id.to_owned(),
            detail: detail.clone(),
        })?
        .template;
    let values = values(&file.inputs, options.inputs)?;
    render_values(
        &template,
        file,
        &source.manifests,
        options.namespace,
        &values,
    )
}

/// The given values that are not empty, each read by its input's schema.
fn values(
    inputs: &[Input],
    given: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, input::InputValue>, RenderError> {
    given
        .iter()
        .filter(|(_, text)| !text.is_empty())
        .map(|(name, text)| {
            let Some(input) = inputs.iter().find(|i| &i.name == name) else {
                return Err(RenderError::UnknownInput(name.clone()));
            };
            let value = input
                .schema
                .parse(text)
                .map_err(|problem| RenderError::Invalid {
                    input: name.clone(),
                    problem,
                })?;
            Ok((name.clone(), value))
        })
        .collect()
}

/// `template`'s objects in `namespace`, patched by `values`, with the install's labels, and its
/// generated Secrets with the names `values` give them.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "templates render objects of any kind"
)]
fn render_values(
    template: &Template,
    file: &zeabur_catalog_format::Template,
    manifests: &str,
    namespace: &str,
    values: &BTreeMap<String, input::InputValue>,
) -> Result<Rendered, RenderError> {
    let id = template.id.as_str();
    let broken = |detail: String| RenderError::Broken {
        template: id.to_owned(),
        detail,
    };
    if !is_dns_label(namespace) {
        return Err(RenderError::Namespace(namespace.to_owned()));
    }
    let mut objects = objects(manifests).map_err(broken)?;
    let names = input::apply(&mut objects, &file.inputs, values)
        .map_err(|e| RenderError::of_apply(id, e))?;
    let labels = zeabur_catalog_engine::template::labels(id, file, values);
    for object in &mut objects {
        let metadata = object
            .as_object_mut()
            .map(|o| o.entry("metadata").or_insert_with(|| json!({})))
            .and_then(Value::as_object_mut)
            .ok_or_else(|| broken("an object that is not a mapping".to_owned()))?;
        metadata.insert("namespace".to_owned(), json!(namespace));
        let Some(object_labels) = metadata
            .entry("labels")
            .or_insert_with(|| json!({}))
            .as_object_mut()
        else {
            return Err(broken(
                "an object whose labels are not a mapping".to_owned(),
            ));
        };
        for (k, v) in &labels {
            object_labels.insert(k.clone(), Value::from(v.as_str()));
        }
    }
    let mut secrets: BTreeMap<String, BTreeMap<String, Generated>> = BTreeMap::new();
    for input in &template.inputs {
        if let (Some(generate), Some(secret)) = (input.generate, &input.secret) {
            let name = names.get(&secret.name).unwrap_or(&secret.name);
            secrets
                .entry(name.clone())
                .or_default()
                .insert(secret.key.clone(), generate);
        }
    }
    Ok(Rendered {
        objects,
        labels,
        secrets,
    })
}

#[cfg(test)]
mod tests {
    use regex::Regex;

    use super::*;

    fn catalog() -> Catalog {
        Catalog::new(&crate::api::fixture().unwrap()).0
    }

    fn templates() -> Result<Vec<Template>, RenderError> {
        catalog().templates()
    }

    fn template(id: &str) -> Result<Template, RenderError> {
        catalog().template(id)
    }

    fn render(id: &str, options: &RenderOptions<'_>) -> Result<Vec<Value>, RenderError> {
        catalog().render(id, options).map(|r| r.objects)
    }

    #[test]
    fn a_generated_value_matches_its_inputs_pattern_in_every_template() {
        let mut generated = 0;
        for template in templates().unwrap() {
            for input in &template.inputs {
                let Some(how) = input.generate else {
                    continue;
                };
                generated += 1;
                let pattern = Regex::new(input.schema.pattern.as_deref().unwrap()).unwrap();
                let value = how.make().unwrap();
                assert!(
                    pattern.is_match(&value),
                    "{}.{}: {value}",
                    template.id,
                    input.name
                );
            }
        }
        assert_ne!(generated, 0);
    }

    #[test]
    fn hex_is_two_digits_a_byte_and_base64url_has_no_padding() {
        let hex = Generated {
            bytes: 16,
            encoding: Encoding::Hex,
        };
        let base64url = Generated {
            bytes: 32,
            encoding: Encoding::Base64url,
        };
        let hex_value = hex.make().unwrap();
        let base64url_value = base64url.make().unwrap();
        assert!(Regex::new("^[0-9a-f]{32}$").unwrap().is_match(&hex_value));
        assert!(
            Regex::new("^[A-Za-z0-9_-]{43}$")
                .unwrap()
                .is_match(&base64url_value)
        );
    }

    /// `file`, a template with only the fields a test reads, with the others a template file
    /// must have.
    fn complete(mut file: Value) -> template::Published {
        fill(
            &mut file,
            &json!({
                "apiVersion": "catalog.zeabur.com/v3",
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
                        "secretRef": {"name": secret, "key": key},
                        "schema": {"type": "string"},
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
    fn a_template_carries_its_groups_and_the_group_of_each_input() {
        let file = complete(json!({
            "groups": [{
                "name": "email",
                "label": "Email",
                "description": "The SMTP server. ",
                "locales": {"zh-TW": {"label": "寄信", "description": "SMTP 伺服器。"}},
            }],
            "inputs": [
                {"name": "a", "label": "A", "required": false, "schema": {"type": "string"}},
                {"name": "b", "label": "B", "group": "email", "required": false, "schema": {"type": "string"}},
            ],
        }));
        let template = read("t", &Ok(file), "", "").unwrap();
        assert_eq!(template.groups.len(), 1);
        assert_eq!(template.groups[0].description, "The SMTP server.");
        assert_eq!(template.groups[0].locales["zh-TW"].label, "寄信");
        let groups: Vec<_> = template.inputs.iter().map(|i| i.group.as_deref()).collect();
        assert_eq!(groups, [None, Some("email")]);
    }

    #[test]
    fn an_input_that_is_not_given_takes_its_default() {
        let template = template("hermes-agent").unwrap();
        assert!(
            template
                .inputs
                .iter()
                .any(|i| i.name == "providerEndpoint" && i.schema.default.is_some())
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
        assert_eq!(shown["schema"]["default"], json!(input.schema.default));
    }

    /// What `catalog crosscheck` records for a template: the options of its end-to-end render
    /// and the objects that the catalogue renders.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Recorded {
        namespace: String,
        inputs: BTreeMap<String, input::InputValue>,
        objects: Vec<Value>,
    }

    impl Recorded {
        /// The inputs as a form writes them.
        fn texts(&self) -> BTreeMap<String, String> {
            self.inputs
                .iter()
                .map(|(k, v)| (k.clone(), v.to_string()))
                .collect()
        }
    }

    fn recorded() -> BTreeMap<String, Recorded> {
        let file = concat!(env!("ZEABUR_CATALOG_BUNDLE"), "/crosscheck.json");
        serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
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
                    inputs: &want.texts(),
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
            let objects = render(
                &template.id,
                &RenderOptions {
                    namespace: "shop",
                    inputs: &recorded[&template.id].texts(),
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
    fn refuses_an_unknown_template_a_wrong_domain_and_a_missing_issuer() {
        let miniflux = template("miniflux").unwrap();
        assert!(miniflux.needs_domain && miniflux.needs_cluster_issuer);
        assert!(!miniflux.inputs.iter().any(|i| i.name == DOMAIN_INPUT));
        let inputs = |domain: &str, issuer: &str| {
            BTreeMap::from([
                (DOMAIN_INPUT.to_owned(), domain.to_owned()),
                (CLUSTER_ISSUER_INPUT.to_owned(), issuer.to_owned()),
            ])
        };
        let ok = inputs("rss.example.com", "letsencrypt");
        let options = RenderOptions {
            namespace: "shop",
            inputs: &ok,
        };
        assert!(render("miniflux", &options).is_ok());
        let ip = inputs("10.0.0.1", "letsencrypt");
        let yaml = inputs("a.example.com'\nkind: Secret", "letsencrypt");
        let no_domain = inputs("", "letsencrypt");
        let no_issuer = inputs("rss.example.com", "");
        let cases: &[(&str, &BTreeMap<String, String>, &str)] = &[
            ("no such template", &ok, "unknown_template"),
            ("an IP address", &ip, "input_invalid"),
            ("a domain that is YAML", &yaml, "input_invalid"),
            ("no domain", &no_domain, "domain_required"),
            ("no issuer", &no_issuer, "cluster_issuer_required"),
        ];
        for (name, inputs, code) in cases {
            let id = if *name == "no such template" {
                "ghost-blog"
            } else {
                "miniflux"
            };
            let options = RenderOptions {
                namespace: "shop",
                inputs,
            };
            assert_eq!(
                render(id, &options).map(|_| ()).map_err(|e| e.code()),
                Err(*code),
                "{name}"
            );
        }
    }

    /// The case code of a refused render, with the input it names.
    fn case_error(error: &RenderError) -> Value {
        let code = match error {
            RenderError::Namespace(_) => "invalid-namespace",
            RenderError::Generated(_) => "generated-input",
            RenderError::NoDomain | RenderError::NoClusterIssuer | RenderError::Missing(_) => {
                "missing-input"
            }
            RenderError::Invalid { .. } => "invalid-value",
            RenderError::UnknownInput(_) => "unknown-input",
            RenderError::UnknownTemplate(_) | RenderError::Broken { .. } => {
                return json!({"unexpected": error.to_string()});
            }
        };
        let input = error.input();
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
            let values: BTreeMap<String, input::InputValue> =
                serde_json::from_value(options["inputs"].clone()).unwrap_or_default();
            let declared = file.template.clone();
            let source = Source {
                file: Ok(file),
                manifests: manifests.to_owned(),
                revision: String::new(),
                measurements: Vec::new(),
            };
            let got = source.read(id).and_then(|template| {
                render_values(
                    &template,
                    &declared,
                    manifests,
                    options["namespace"].as_str().unwrap(),
                    &values,
                )
            });
            let got = match got {
                Ok(rendered) if case["want"].get("secrets").is_some() => {
                    let secrets: Vec<&String> = rendered.secrets.keys().collect();
                    json!({"objects": rendered.objects, "secrets": secrets})
                }
                Ok(rendered) => json!({"objects": rendered.objects}),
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
                .any(|r| r.risk.contains("open to anyone") && !r.mitigation.is_empty())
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
        let read = |manifests: &'static str| {
            Source {
                file: Ok(miniflux_files()),
                manifests: manifests.to_owned(),
                revision: String::new(),
                measurements: Vec::new(),
            }
            .read("miniflux")
            .unwrap()
            .documentation
        };
        let documented = "apiVersion: v1
kind: Service
metadata:
  name: plain
  annotations: {org.opencontainers.image.documentation: 'http://example.test/'}
---
apiVersion: apps/v1
kind: Deployment
metadata:
  name: miniflux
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
                inputs: &none,
            },
        )
        .unwrap();
        assert!(objects.iter().any(|o| o["kind"] == "Deployment"));
    }

    /// A template file of the fixture API, and the two files of Miniflux it was made
    /// from, at the same commit.
    fn miniflux() -> TemplateFile {
        serde_json::from_slice(&crate::api::fixture_file("templates/miniflux.json").unwrap())
            .unwrap()
    }

    /// Miniflux's `template.yaml`, with the services that the API derives from its
    /// `manifests.yaml`.
    fn miniflux_files() -> template::Published {
        let fetched = miniflux();
        template::Published {
            template: serde_saphyr::from_str(include_str!(
                "../tests/catalog-api/miniflux/template.yaml"
            ))
            .unwrap(),
            services: fetched.template.services,
        }
    }

    #[test]
    fn a_template_from_the_api_reads_and_renders_as_its_files_do() {
        let fetched = Source::from(miniflux());
        let written = Source {
            file: Ok(miniflux_files()),
            manifests: include_str!("../tests/catalog-api/miniflux/manifests.yaml").to_owned(),
            revision: fetched.revision.clone(),
            measurements: Vec::new(),
        };
        assert_eq!(fetched.read("miniflux"), written.read("miniflux"));

        let inputs = BTreeMap::from([
            (DOMAIN_INPUT.to_owned(), "rss.example.com".to_owned()),
            (CLUSTER_ISSUER_INPUT.to_owned(), "letsencrypt".to_owned()),
        ]);
        let options = RenderOptions {
            namespace: "shop",
            inputs: &inputs,
        };
        assert_eq!(
            render_source("miniflux", &fetched, &options)
                .unwrap()
                .objects,
            render_source("miniflux", &written, &options)
                .unwrap()
                .objects
        );
    }

    #[test]
    fn every_template_of_the_snapshot_is_offered_with_its_revision_and_measurements() {
        let snapshot = crate::api::fixture().unwrap();
        let (catalog, dropped) = Catalog::new(&snapshot);
        assert_eq!(dropped, []);
        let offered: Vec<String> = catalog
            .templates()
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(
            offered,
            snapshot.templates.keys().cloned().collect::<Vec<_>>()
        );
        assert_eq!(
            catalog.template("ghost").unwrap().revision,
            snapshot.templates["ghost"].source_digest
        );
        assert!(
            catalog
                .idle("ghost")
                .is_some_and(|idle| idle.memory_bytes > 0)
        );
        assert_eq!(catalog.id("ghost"), Some("ghost"));
        assert_eq!(catalog.id("not-a-template"), None);
    }

    #[test]
    fn a_template_that_needs_a_component_the_catalog_lacks_is_dropped() {
        let mut snapshot = crate::api::fixture().unwrap();
        snapshot.components.remove("cloudnative-pg");
        let (catalog, dropped) = Catalog::new(&snapshot);
        let miniflux = dropped.iter().find(|d| d.id == "miniflux").unwrap();
        assert!(miniflux.reason.contains("cloudnative-pg"), "{dropped:?}");
        assert_eq!(
            catalog.template("miniflux").map_err(|e| e.code()),
            Err("unknown_template")
        );
        assert!(catalog.template("nginx").is_ok());
    }

    #[test]
    fn a_template_file_that_does_not_decode_is_dropped_with_why() {
        let mut snapshot = crate::api::fixture().unwrap();
        snapshot.templates.remove("ghost");
        snapshot
            .template_problems
            .insert("ghost".to_owned(), "expected a sequence".to_owned());
        let (catalog, dropped) = Catalog::new(&snapshot);
        assert_eq!(
            dropped,
            [Dropped {
                id: "ghost".to_owned(),
                reason: "expected a sequence".to_owned(),
            }]
        );
        assert!(catalog.template("ghost").is_err());
    }

    fn export(id: &str, inputs: &[(&str, &str)]) -> Result<Vec<Value>, RenderError> {
        let mut given = BTreeMap::from([
            (DOMAIN_INPUT.to_owned(), "app.example.com".to_owned()),
            (CLUSTER_ISSUER_INPUT.to_owned(), "letsencrypt".to_owned()),
        ]);
        given.extend(
            inputs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
        );
        catalog().export(
            id,
            &RenderOptions {
                namespace: "shop",
                inputs: &given,
            },
        )
    }

    #[test]
    fn an_export_writes_what_is_given_and_refuses_a_missing_input() {
        assert_eq!(
            export("wordpress", &[]),
            Err(RenderError::Missing("adminEmail".to_owned()))
        );
        let given = export("wordpress", &[("adminEmail", "me@example.com")]).unwrap();
        let text = serde_saphyr::to_string(&given).unwrap();
        assert!(text.contains("me@example.com"), "{text}");
        assert!(
            given
                .iter()
                .all(|o| o.pointer("/metadata/namespace") == Some(&json!("shop")))
        );
    }

    #[test]
    fn every_template_exports_with_its_e2e_inputs() {
        let recorded = recorded();
        for template in templates().unwrap() {
            let objects = catalog()
                .export(
                    &template.id,
                    &RenderOptions {
                        namespace: "shop",
                        inputs: &recorded[&template.id].texts(),
                    },
                )
                .unwrap_or_else(|e| panic!("{}: {e}", template.id));
            assert!(!objects.is_empty(), "{}", template.id);
        }
    }

    /// The generated Secrets among the objects of an export.
    fn secrets_of(objects: &[Value]) -> Vec<Value> {
        objects
            .iter()
            .filter(|o| o["kind"] == "Secret" && o["stringData"].is_object())
            .cloned()
            .collect()
    }

    #[test]
    fn an_export_generates_the_secrets_of_generated_inputs() {
        let first = export("miniflux", &[]).unwrap();
        let [secret] = secrets_of(&first).try_into().unwrap();
        assert_eq!(secret["metadata"]["name"], "miniflux-secrets");
        assert_eq!(secret["metadata"]["namespace"], "shop");
        assert_eq!(
            secret["metadata"]["labels"]["templates.zeabur.com/template"],
            "miniflux"
        );
        let password = secret["stringData"]["admin-password"].as_str().unwrap();
        assert_eq!(password.len(), 43, "32 bytes in unpadded base64url");
        let again = export("miniflux", &[]).unwrap();
        assert_ne!(
            secrets_of(&again),
            secrets_of(&first),
            "each export makes new values"
        );
    }

    #[test]
    fn a_name_renames_the_generated_secret_and_the_instance() {
        let render = |inputs: &[(&str, &str)]| {
            let inputs = inputs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect();
            let options = RenderOptions {
                namespace: "shop",
                inputs: &inputs,
            };
            catalog().render("dragonfly", &options).unwrap()
        };
        let named = render(&[("name", "cache")]);
        assert_eq!(named.secrets.keys().collect::<Vec<_>>(), ["cache-auth"]);
        assert_eq!(named.labels["app.kubernetes.io/instance"], "cache");
        for object in &named.objects {
            assert_eq!(
                object["metadata"]["labels"]["app.kubernetes.io/instance"], "cache",
                "{object}"
            );
        }
        let unnamed = render(&[]);
        assert_eq!(
            unnamed.secrets.keys().collect::<Vec<_>>(),
            ["dragonfly-auth"]
        );
        assert_eq!(unnamed.labels["app.kubernetes.io/instance"], "dragonfly");
    }

    #[test]
    fn an_export_refuses_what_a_deploy_refuses() {
        assert_eq!(
            export("nope", &[]),
            Err(RenderError::UnknownTemplate("nope".to_owned()))
        );
        assert_eq!(
            export("wordpress", &[("adminEmail", "nope")]),
            Err(RenderError::Invalid {
                input: "adminEmail".to_owned(),
                problem: ValueProblem::Pattern,
            })
        );
        assert_eq!(
            export("miniflux", &[("adminPassword", "x")]),
            Err(RenderError::Generated("adminPassword".to_owned()))
        );
    }

    fn secret_keys_of(id: &str, input: &str) -> (bool, Vec<String>) {
        let template = template(id).unwrap();
        let input = template.inputs.iter().find(|i| i.name == input).unwrap();
        (input.names_secret, input.secret_keys.clone())
    }

    #[test]
    fn an_input_whose_value_names_a_secret_carries_the_keys_the_objects_read() {
        let keys = |keys: &[&str]| (true, keys.iter().map(|k| (*k).to_owned()).collect());
        assert_eq!(
            secret_keys_of("hermes-agent", "providerSecret"),
            keys(&["api-key"])
        );
        assert_eq!(
            secret_keys_of("dify", "storageSecret"),
            keys(&["access-key", "secret-key"])
        );
        assert_eq!(
            secret_keys_of("ghost", "smtpSecret"),
            keys(&["password", "username"])
        );
        assert_eq!(secret_keys_of("hermes-agent", "model"), (false, Vec::new()));
        let shown = serde_json::to_value(
            template("hermes-agent")
                .unwrap()
                .inputs
                .iter()
                .find(|i| i.name == "providerSecret")
                .unwrap(),
        )
        .unwrap();
        assert_eq!(shown["namesSecret"], true);
        assert_eq!(shown["secretKeys"], json!(["api-key"]));
    }

    #[test]
    fn only_a_patch_that_puts_the_whole_value_in_a_secret_reference_names_a_secret() {
        let file = |value: &str, path: &str| {
            Ok(complete(json!({"inputs": [{
                "name": "s", "label": "S", "required": true, "schema": {"type": "string"},
                "patches": [{"target": {"kind": "Pod", "name": "app"},
                    "patch": [{"op": "replace", "path": path, "value": value}]}],
            }]})))
        };
        let manifests = "apiVersion: v1
kind: Pod
metadata: {name: app}
spec:
  containers:
    - name: app
      image: app
      env:
        - name: KEY
          valueFrom: {secretKeyRef: {name: x, key: token}}
  volumes:
    - name: ca
      secret:
        secretName: x
        items: [{key: ca.crt, path: ca.crt}]
";
        let env = "/spec/containers/0/env/0/valueFrom/secretKeyRef/name";
        let volume = "/spec/volumes/0/secret/secretName";
        let keys = |value: &str, path: &str| {
            let input = &read("t", &file(value, path), manifests, "").unwrap().inputs[0];
            (input.names_secret, input.secret_keys.clone())
        };
        assert_eq!(keys("$value", env), (true, vec!["token".to_owned()]));
        assert_eq!(keys("$value", volume), (true, vec!["ca.crt".to_owned()]));
        assert_eq!(keys("$value-app", env), (false, Vec::new()));
        assert_eq!(
            keys("$value", "/spec/containers/0/env/0/value"),
            (false, Vec::new())
        );
    }
}
