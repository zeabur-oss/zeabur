//! The OpenAPI v3 documents of the in-memory cluster: the built-in kinds as k8s-openapi describes
//! them, from Kubernetes' published document, and the custom kinds of `State::definitions`.

use k8s_openapi::Resource;
use k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use k8s_openapi::api::batch::v1::{CronJob, Job};
use k8s_openapi::api::core::v1::{
    ConfigMap, PersistentVolumeClaim, Pod, Secret, Service, ServiceAccount,
};
use k8s_openapi::api::networking::v1::{Ingress, NetworkPolicy};
use k8s_openapi::api::policy::v1::PodDisruptionBudget;
use k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use schemars::generate::SchemaSettings;
use schemars::{JsonSchema, SchemaGenerator};
use serde_json::from_value;

use crate::kind_schema::{Components, Document, GroupVersionKind, KindSchema, Schema};

/// The schema of `kind`, by the same selection as from kube-apiserver.
pub(super) fn kind_schema(
    definitions: &[CustomResourceDefinition],
    kind: &GroupVersionKind,
) -> Result<Option<KindSchema>, serde_json::Error> {
    let mut document = builtin()?;
    if let Some(schema) = custom(definitions, kind)? {
        document
            .components
            .schemas
            .insert(format!("{}.{}", kind.group, kind.kind), schema);
    }
    Ok(document.kind(kind))
}

/// The schemas of the built-in kinds, each with the kind it describes, as kube-apiserver marks it.
fn builtin() -> Result<Document, serde_json::Error> {
    let settings =
        SchemaSettings::openapi3().with(|s| s.definitions_path = "/components/schemas".into());
    let mut generator = settings.into_generator();
    let kinds = [
        describe::<ConfigMap>(&mut generator),
        describe::<CronJob>(&mut generator),
        describe::<DaemonSet>(&mut generator),
        describe::<Deployment>(&mut generator),
        describe::<HorizontalPodAutoscaler>(&mut generator),
        describe::<Ingress>(&mut generator),
        describe::<Job>(&mut generator),
        describe::<NetworkPolicy>(&mut generator),
        describe::<PersistentVolumeClaim>(&mut generator),
        describe::<Pod>(&mut generator),
        describe::<PodDisruptionBudget>(&mut generator),
        describe::<Secret>(&mut generator),
        describe::<Service>(&mut generator),
        describe::<ServiceAccount>(&mut generator),
        describe::<StatefulSet>(&mut generator),
    ];
    let mut components = Components {
        schemas: generator
            .take_definitions(true)
            .into_iter()
            .map(|(name, schema)| Ok((name, from_value(schema)?)))
            .collect::<Result<_, serde_json::Error>>()?,
    };
    for (name, kind) in kinds {
        if let Some(schema) = components.schemas.get_mut(&name) {
            schema.kinds.push(kind);
        }
    }
    Ok(Document { components })
}

/// Adds the schema of `K`, and gives its name and kind.
fn describe<K: Resource + JsonSchema>(
    generator: &mut SchemaGenerator,
) -> (String, GroupVersionKind) {
    generator.subschema_for::<K>();
    let kind = GroupVersionKind {
        group: K::GROUP.to_owned(),
        version: K::VERSION.to_owned(),
        kind: K::KIND.to_owned(),
    };
    (K::schema_name().into_owned(), kind)
}

/// The schema a CustomResourceDefinition gives `wanted`, with the metadata of every object.
fn custom(
    definitions: &[CustomResourceDefinition],
    wanted: &GroupVersionKind,
) -> Result<Option<Schema>, serde_json::Error> {
    let described = definitions
        .iter()
        .map(|definition| &definition.spec)
        .filter(|spec| spec.group == wanted.group && spec.names.kind == wanted.kind)
        .flat_map(|spec| &spec.versions)
        .find(|version| version.name == wanted.version)
        .and_then(|version| version.schema.as_ref()?.open_api_v3_schema.as_ref());
    let Some(described) = described else {
        return Ok(None);
    };
    let mut schema: Schema = from_value(serde_json::to_value(described)?)?;
    schema.kinds.push(wanted.clone());
    let metadata = Schema {
        reference: Some(format!(
            "#/components/schemas/{}",
            ObjectMeta::schema_name()
        )),
        ..Schema::default()
    };
    schema.properties.insert("metadata".to_owned(), metadata);
    Ok(Some(schema))
}
