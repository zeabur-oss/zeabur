//! A project's ConfigMaps, its Secrets' keys, and a Secret's values on request.

use std::collections::BTreeMap;

use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use zeabur_kube::ClusterExt as _;
use zeabur_kube::k8s_openapi::api::core::v1::{ConfigMap, Secret};
use zeabur_model::{ObjectReference, ResourceKind, id};

use crate::error::{ApiError, Problems, get_read, list_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::Person;
use crate::views::{
    ConfigMapList, ConfigMapView, RevealedSecret, SecretKeys, SecretKeysList, SecretValue,
};

/// The ConfigMaps of a project, in full, sorted by name. Lists ConfigMaps only.
#[utoipa::path(get, path = "/api/v1/projects/{project}/configmaps", tag = "resources",
    operation_id = "listConfigMaps",
    params(("project" = crate::rules::ProjectName, Path)),
    responses((status = 200, body = ConfigMapList), Problems<403>))]
pub(crate) async fn config_maps(
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<ConfigMapList>, ApiError> {
    let config_maps = cluster
        .list::<ConfigMap>(Some(&project))
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("ConfigMaps in project {project}"),
                list_read("", "configmaps", Some(&project)),
            )
        })?;
    let mut items: Vec<ConfigMapView> = config_maps
        .into_iter()
        .map(|cm| {
            let name = cm.metadata.name.as_deref().unwrap_or_default();
            ConfigMapView {
                id: id::resource(&project, ResourceKind::ConfigMap, name),
                origin: ObjectReference {
                    resource_version: cm.metadata.resource_version,
                    ..ObjectReference::complete("v1", "ConfigMap", Some(&project), name)
                },
                data: cm.data.unwrap_or_default(),
                binary_keys: cm.binary_data.unwrap_or_default().into_keys().collect(),
            }
        })
        .collect();
    items.sort_by(|a, b| a.origin.name.cmp(&b.origin.name));
    Ok(Json(ConfigMapList { items }))
}

/// The Secrets of a project by name and key names, sorted, as the person lists them. The values
/// are dropped as soon as the list is read and never leave the server. Helm release Secrets and
/// service account tokens are left out: no form offers them.
#[utoipa::path(get, path = "/api/v1/projects/{project}/secrets", tag = "resources",
    operation_id = "listSecretKeys",
    params(("project" = crate::rules::ProjectName, Path)),
    responses((status = 200, body = SecretKeysList), Problems<403>))]
pub(crate) async fn secret_keys(
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<SecretKeysList>, ApiError> {
    let secrets = cluster.list::<Secret>(Some(&project)).await.map_err(|e| {
        read_problem(
            e,
            &format!("Secrets in project {project}"),
            list_read("", "secrets", Some(&project)),
        )
    })?;
    let mut items: Vec<SecretKeys> = secrets.into_iter().filter_map(keys_of).collect();
    items.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Json(SecretKeysList { items }))
}

/// `secret`'s name and sorted keys, its values dropped; `None` for a Helm release or a service
/// account token.
fn keys_of(secret: Secret) -> Option<SecretKeys> {
    let name = secret.metadata.name?;
    let token = secret.type_.as_deref() == Some("kubernetes.io/service-account-token");
    if token || name.starts_with("sh.helm.release.") {
        return None;
    }
    let data = secret.data.unwrap_or_default().into_keys();
    let string_data = secret.string_data.unwrap_or_default().into_keys();
    let keys: std::collections::BTreeSet<String> = data.chain(string_data).collect();
    Some(SecretKeys {
        resource_version: secret.metadata.resource_version,
        name,
        keys: keys.into_iter().collect(),
    })
}

/// A Secret's values. A `POST`, so that it is always a deliberate action and never prefetched;
/// the response is never cached, and nothing in Zeabur logs or keeps it.
#[utoipa::path(post, path = "/api/v1/projects/{project}/secrets/{name}/reveal", tag = "resources",
    operation_id = "revealSecret",
    params(("project" = crate::rules::ProjectName, Path), ("name" = String, Path)),
    responses((status = 200, body = RevealedSecret), Problems<403>))]
pub(crate) async fn reveal_secret(
    Person(cluster): Person,
    Path((project, name)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let read = cluster
        .reveal_versioned_secret(&project, &name)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("secret {name}"),
                get_read("", "secrets", Some(&project), &name),
            )
        })?;
    let body = RevealedSecret {
        origin: ObjectReference {
            resource_version: read.resource_version,
            ..ObjectReference::complete("v1", "Secret", Some(&project), &name)
        },
        values: read
            .values
            .into_iter()
            .map(|(key, bytes)| (key, secret_value(bytes)))
            .collect::<BTreeMap<_, _>>(),
    };
    // `Cache-Control: no-store`, as on every answer, comes from the router (`crate::cache`).
    Ok(Json(body).into_response())
}

fn secret_value(bytes: Vec<u8>) -> SecretValue {
    match String::from_utf8(bytes) {
        Ok(text) => SecretValue {
            value: text,
            encoding: "utf-8".to_owned(),
        },
        Err(error) => SecretValue {
            value: base64(error.as_bytes()),
            encoding: "base64".to_owned(),
        },
    }
}

/// Standard base64 with padding (RFC 4648 §4).
fn base64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(name: &str, type_: &str, keys: &[&str]) -> Secret {
        serde_json::from_value(serde_json::json!({
            "metadata": {"name": name},
            "type": type_,
            "data": keys.iter().map(|k| (*k, "dmFsdWU=")).collect::<BTreeMap<_, _>>(),
        }))
        .unwrap()
    }

    #[test]
    fn a_secret_is_listed_by_its_sorted_keys_but_not_a_helm_release_or_a_token() {
        assert_eq!(
            keys_of(secret("s3", "Opaque", &["secret-key", "access-key"])),
            Some(SecretKeys {
                resource_version: None,
                name: "s3".to_owned(),
                keys: vec!["access-key".to_owned(), "secret-key".to_owned()],
            })
        );
        assert_eq!(
            keys_of(secret(
                "sh.helm.release.v1.app.v1",
                "helm.sh/release.v1",
                &["release"]
            )),
            None
        );
        assert_eq!(
            keys_of(secret(
                "default-token",
                "kubernetes.io/service-account-token",
                &["token"]
            )),
            None
        );
    }

    #[test]
    fn base64_matches_rfc_4648_test_vectors() {
        for (input, output) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(input.as_bytes()), output);
        }
    }

    #[test]
    fn binary_values_are_base64_and_text_is_kept() {
        assert_eq!(secret_value(b"hunter2".to_vec()).encoding, "utf-8");
        let binary = secret_value(vec![0xFF, 0x00]);
        assert_eq!(
            (binary.value.as_str(), binary.encoding.as_str()),
            ("/wA=", "base64")
        );
    }
}
