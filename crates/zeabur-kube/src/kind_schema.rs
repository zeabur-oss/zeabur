//! The JSON Schema of one kind, from the OpenAPI v3 documents of kube-apiserver [k8s-openapi-v3].
//!
//! `/openapi/v3` lists one document per group and version, each under a URL with the hash of its
//! content. The documents describe every kind and request of a version, megabytes for the core
//! group, so [`Document::kind`] keeps one kind and the schemas it refers to. Every signed-in person
//! may read them through the default `system:discovery` role; a cluster without that binding
//! refuses with `403`.
//!
//! [k8s-openapi-v3]: https://kubernetes.io/docs/concepts/overview/kubernetes-api/#openapi-v3

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::port::ClusterError;
use crate::request;

/// The path of the index, and of every document it lists.
const INDEX: &str = "/openapi/v3";

/// The longest answer read, for the index or a document.
const LIMIT: usize = 32 * 1024 * 1024;

/// Where the schemas of a document refer to each other.
const COMPONENTS: &str = "#/components/schemas/";

/// How the names of the schemas of Kubernetes itself begin.
const BUILT_IN: [&str; 2] = ["io.k8s.api.", "io.k8s.apimachinery."];

/// The documents of a cluster, by path (`api/v1`, `apis/apps/v1`).
#[derive(Debug, Deserialize)]
struct Index {
    #[serde(default)]
    paths: BTreeMap<String, Entry>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    #[serde(rename = "serverRelativeURL")]
    server_relative_url: String,
}

/// The document of one group and version, as far as it is read.
#[derive(Debug, Deserialize)]
pub(crate) struct Document {
    #[serde(default)]
    pub(crate) components: Components,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct Components {
    #[serde(default)]
    pub(crate) schemas: BTreeMap<String, Schema>,
}

/// The JSON Schema of a kind. It refers only to its own [`KindSchema::defs`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KindSchema {
    /// The kind's schema.
    #[serde(flatten)]
    pub root: Schema,
    /// The schemas it refers to, directly or through others.
    #[serde(rename = "$defs")]
    pub defs: BTreeMap<String, Schema>,
}

/// A schema, with the keywords that say which fields an object may have and what they are for.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schema {
    /// The schema this one stands for.
    #[serde(rename = "$ref", default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// What the field is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The JSON type.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub type_: Option<String>,
    /// The format of a string or number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// What kube-apiserver sets when the field is left out.
    #[expect(clippy::disallowed_types, reason = "a value is of the field's type")]
    #[serde(default, skip_serializing)]
    pub default: Option<serde_json::Value>,
    /// Whether `null` is a value too, as OpenAPI 3.0 writes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nullable: bool,
    /// The only values.
    ///
    /// Edge: a value is of the field's type.
    #[expect(clippy::disallowed_types, reason = "a value is of the field's type")]
    #[serde(rename = "enum", default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<serde_json::Value>,
    /// The fields that a person must write.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required: Vec<String>,
    /// The fields.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, Self>,
    /// The fields of any other name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub additional_properties: Option<Additional>,
    /// The items of a list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<Box<Self>>,
    /// Schemas that all apply.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub all_of: Vec<Self>,
    /// Schemas of which at least one applies.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub any_of: Vec<Self>,
    /// Schemas of which exactly one applies.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub one_of: Vec<Self>,
    /// The kinds this is the schema of.
    #[serde(
        rename = "x-kubernetes-group-version-kind",
        default,
        skip_serializing_if = "Vec::is_empty"
    )]
    pub kinds: Vec<GroupVersionKind>,
    /// The field is an integer or a string.
    #[serde(
        rename = "x-kubernetes-int-or-string",
        default,
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub int_or_string: bool,
    /// kube-apiserver keeps fields that the schema does not name.
    #[serde(
        rename = "x-kubernetes-preserve-unknown-fields",
        default,
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub preserve_unknown_fields: bool,
}

/// What `additionalProperties` says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Additional {
    /// Whether there may be other fields.
    Allowed(bool),
    /// The schema of each other field.
    Schema(Box<Schema>),
}

/// A kind at one version of its group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupVersionKind {
    /// The API group, empty for the core group.
    pub group: String,
    /// The version.
    pub version: String,
    /// The kind.
    pub kind: String,
}

impl Schema {
    /// The schemas directly inside this one.
    fn children_mut(&mut self) -> impl Iterator<Item = &mut Self> {
        let additional = match &mut self.additional_properties {
            Some(Additional::Schema(schema)) => Some(schema.as_mut()),
            Some(Additional::Allowed(_)) | None => None,
        };
        self.properties
            .values_mut()
            .chain(additional)
            .chain(self.items.as_deref_mut())
            .chain(&mut self.all_of)
            .chain(&mut self.any_of)
            .chain(&mut self.one_of)
    }

    /// Leaves out of `required` the fields that kube-apiserver fills in before it checks them.
    fn require_only_unset(&mut self) {
        let properties = &self.properties;
        self.required
            .retain(|name| properties.get(name).is_none_or(|p| p.default.is_none()));
        for child in self.children_mut() {
            child.require_only_unset();
        }
    }

    /// Points every reference to a component at `$defs`, and adds its name to `names`.
    fn refer_to_defs(&mut self, names: &mut Vec<String>) {
        if let Some(name) = self
            .reference
            .as_deref()
            .and_then(|reference| reference.strip_prefix(COMPONENTS))
            .map(str::to_owned)
        {
            self.reference = Some(format!("#/$defs/{name}"));
            names.push(name);
        }
        for child in self.children_mut() {
            child.refer_to_defs(names);
        }
    }
}

impl Document {
    /// The schema of `kind`, with the schemas it refers to; `None` when the document has none.
    pub(crate) fn kind(mut self, kind: &GroupVersionKind) -> Option<KindSchema> {
        let schemas = &mut self.components.schemas;
        // The default of a built-in kind's field is Go's zero value, also where the field is
        // required.
        for (_, schema) in schemas
            .iter_mut()
            .filter(|(name, _)| !BUILT_IN.iter().any(|prefix| name.starts_with(prefix)))
        {
            schema.require_only_unset();
        }
        let mut root = schemas
            .values()
            .find(|schema| schema.kinds.contains(kind))?
            .clone();
        let mut names = Vec::new();
        root.refer_to_defs(&mut names);
        let mut defs = BTreeMap::new();
        let mut seen = BTreeSet::new();
        while let Some(name) = names.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            if let Some(mut schema) = schemas.remove(&name) {
                schema.refer_to_defs(&mut names);
                defs.insert(name, schema);
            }
        }
        Some(KindSchema { root, defs })
    }
}

/// The schema of `kind`; `None` when the cluster does not describe it.
pub(crate) async fn read(
    client: &kube::Client,
    kind: &GroupVersionKind,
) -> Result<Option<KindSchema>, ClusterError> {
    let index: Index = get(client, INDEX).await?;
    let path = if kind.group.is_empty() {
        format!("api/{}", kind.version)
    } else {
        format!("apis/{}/{}", kind.group, kind.version)
    };
    let Some(entry) = index.paths.get(&path) else {
        return Ok(None);
    };
    let url = entry.server_relative_url.as_str();
    if !url.starts_with(&format!("{INDEX}/")) {
        return Err(ClusterError::Decode(format!(
            "the OpenAPI index lists {path} outside {INDEX}"
        )));
    }
    let document: Document = get(client, url).await?;
    Ok(document.kind(kind))
}

async fn get<T: serde::de::DeserializeOwned>(
    client: &kube::Client,
    url: &str,
) -> Result<T, ClusterError> {
    let body = request::get(client, url, LIMIT).await?;
    serde_json::from_slice(&body).map_err(|e| ClusterError::Decode(e.to_string()))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A document as kube-apiserver writes it: a field that refers to a schema wraps the reference
    /// in `allOf`, and the document also holds paths and schemas of other kinds.
    #[test]
    fn a_kind_keeps_only_the_schemas_it_refers_to() {
        let document: Document = serde_json::from_value(json!({
            "openapi": "3.0.0",
            "paths": {"/apis/example.com/v1/": {"get": {"operationId": "getResources"}}},
            "components": {"schemas": {
                "com.example.v1.Widget": {
                    "description": "Widget is an example.",
                    "type": "object",
                    "required": ["kind", "spec"],
                    "properties": {
                        "kind": {"type": "string"},
                        "spec": {"default": {}, "description": "What it does.",
                                 "allOf": [{"$ref": "#/components/schemas/com.example.v1.Spec"}]}},
                    "x-kubernetes-group-version-kind": [
                        {"group": "example.com", "kind": "Widget", "version": "v1"}]},
                "com.example.v1.Spec": {
                    "type": "object",
                    "properties": {
                        "mode": {"type": "string", "enum": ["fast", "slow"], "default": "slow"},
                        "parts": {"type": "array", "x-kubernetes-list-type": "atomic",
                                  "items": {"$ref": "#/components/schemas/com.example.v1.Part"}},
                        "port": {"x-kubernetes-int-or-string": true},
                        "values": {"type": "object", "nullable": true,
                                   "x-kubernetes-preserve-unknown-fields": true}}},
                "com.example.v1.Part": {
                    "type": "object",
                    "additionalProperties": {"$ref": "#/components/schemas/com.example.v1.Part"}},
                "com.example.v1.WidgetList": {"type": "object",
                    "x-kubernetes-group-version-kind": [
                        {"group": "example.com", "kind": "WidgetList", "version": "v1"}]}
            }}
        }))
        .unwrap();

        let schema = document
            .kind(&GroupVersionKind {
                group: "example.com".to_owned(),
                version: "v1".to_owned(),
                kind: "Widget".to_owned(),
            })
            .unwrap();

        assert_eq!(
            serde_json::to_value(schema).unwrap(),
            json!({
                "description": "Widget is an example.",
                "type": "object",
                "required": ["kind"],
                "properties": {
                    "kind": {"type": "string"},
                    "spec": {"description": "What it does.",
                             "allOf": [{"$ref": "#/$defs/com.example.v1.Spec"}]}},
                "x-kubernetes-group-version-kind": [
                    {"group": "example.com", "kind": "Widget", "version": "v1"}],
                "$defs": {
                    "com.example.v1.Spec": {
                        "type": "object",
                        "properties": {
                            "mode": {"type": "string", "enum": ["fast", "slow"]},
                            "parts": {"type": "array",
                                      "items": {"$ref": "#/$defs/com.example.v1.Part"}},
                            "port": {"x-kubernetes-int-or-string": true},
                            "values": {"type": "object", "nullable": true,
                                       "x-kubernetes-preserve-unknown-fields": true}}},
                    "com.example.v1.Part": {
                        "type": "object",
                        "additionalProperties": {"$ref": "#/$defs/com.example.v1.Part"}}
                }
            })
        );
    }

    /// Answers each request by its path until the client is dropped, and gives the paths asked.
    async fn serve(
        listener: tokio::net::TcpListener,
        answers: &[(&str, u16, serde_json::Value)],
    ) -> Vec<String> {
        use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
        let mut asked = Vec::new();
        let (socket, _) = listener.accept().await.unwrap();
        let mut socket = BufReader::new(socket);
        loop {
            let mut request = String::new();
            if socket.read_line(&mut request).await.unwrap_or(0) == 0 {
                return asked;
            }
            let mut header = String::new();
            while socket.read_line(&mut header).await.unwrap() > 2 {
                header.clear();
            }
            let path = request.split(' ').nth(1).unwrap().to_owned();
            let (_, status, body) = answers.iter().find(|(p, ..)| *p == path).unwrap();
            let body = body.to_string();
            let answer = format!(
                "HTTP/1.1 {status} \r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(answer.as_bytes()).await.unwrap();
            asked.push(path);
        }
    }

    async fn read_from(
        kind: &GroupVersionKind,
        answers: &[(&str, u16, serde_json::Value)],
    ) -> (Result<Option<KindSchema>, ClusterError>, Vec<String>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let client = kube::Client::try_from(kube::Config::new(url.parse().unwrap())).unwrap();
        tokio::join!(
            async move {
                let found = read(&client, kind).await;
                drop(client);
                found
            },
            serve(listener, answers)
        )
    }

    fn config_map() -> GroupVersionKind {
        GroupVersionKind {
            group: String::new(),
            version: "v1".to_owned(),
            kind: "ConfigMap".to_owned(),
        }
    }

    #[tokio::test]
    async fn the_document_is_read_at_the_url_the_index_gives() {
        let document = "/openapi/v3/api/v1?hash=0A1B";
        let answers = [
            (
                "/openapi/v3",
                200,
                json!({"paths": {"api/v1": {"serverRelativeURL": document}}}),
            ),
            (
                document,
                200,
                json!({"components": {"schemas": {"ConfigMap": {"type": "object",
                    "x-kubernetes-group-version-kind": [
                        {"group": "", "version": "v1", "kind": "ConfigMap"}]}}}}),
            ),
        ];

        let (schema, asked) = read_from(&config_map(), &answers).await;

        assert_eq!(
            schema.unwrap().unwrap().root.type_.as_deref(),
            Some("object")
        );
        assert_eq!(asked, ["/openapi/v3", document]);
    }

    #[tokio::test]
    async fn a_refused_index_is_the_refusal() {
        let answers = [(
            "/openapi/v3",
            403,
            json!({"kind": "Status", "apiVersion": "v1", "status": "Failure", "code": 403,
                   "reason": "Forbidden", "message": "cannot get path \"/openapi/v3\""}),
        )];

        let (refused, _) = read_from(&config_map(), &answers).await;

        let Err(ClusterError::Status(status)) = refused else {
            panic!("{refused:?}");
        };
        assert_eq!((status.code, status.reason.as_str()), (403, "Forbidden"));
    }
}
