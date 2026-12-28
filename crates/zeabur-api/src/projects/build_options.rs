//! The changes that give a `Build` new options: `POST /projects/{p}/builds/{build}/options`.
//!
//! The options form sends the directory, the Dockerfile, the variables to remove and the ones to
//! set. The answer is a draft of the changes to plan, which read the `Build` as it is now:
//!
//! - a `buildOptions` change for the paths and for the variables that read from the `Build`'s
//!   Secret, `<build>-build-env`;
//! - the values go in that Secret, as a `data` change when the service still has it and as a new
//!   Secret otherwise. A value is never in the `Build`;
//! - a `delete` of that Secret when the `Build` was its only reader and reads it no more, so the
//!   next variable can make it again.
//!
//! Nothing is written.

use std::collections::BTreeMap;

use axum::extract::State;
use serde::Deserialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::ClusterExt as _;
use zeabur_kube::k8s_openapi::api::core::v1::Secret;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_modules::Reading;
use zeabur_modules::zeabur_builder::{self, BUILDS, ZeaburBuilderBuild, ZeaburBuilderEnv};
use zeabur_plan::{
    BuildOptionsChange, Change, DataEdit, DataKind, Draft, EnvEdit, EnvValueFrom, LABEL_SERVICE,
    NameValue, ResourceRef, made_for, service_labels, variables_name,
};

use crate::error::{ApiError, Problems, get_read, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// What the options form holds.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BuildOptionsForm {
    /// The build context inside the repository or folder; empty for its root.
    pub directory: String,
    /// The Dockerfile, relative to the context; empty for `Dockerfile`.
    pub dockerfile: String,
    /// The variables to remove.
    #[serde(default)]
    pub removed: Vec<String>,
    /// The variables to set, each with its value.
    #[serde(default)]
    pub set: Vec<NameValue>,
}

/// A path inside the repository as the `Build` takes it: no `./` or `/` in front, no `/` behind.
fn clean_path(path: &str) -> String {
    let trimmed = path.trim();
    let rest = match trimmed.strip_prefix('.') {
        Some(after) if after.starts_with('/') => after,
        _ => trimmed,
    };
    rest.trim_start_matches('/')
        .trim_end_matches('/')
        .to_owned()
}

fn reads(build: &ZeaburBuilderBuild, secret: &str, name: &str) -> bool {
    build.env.iter().any(|e| {
        e.name == name && e.secret_name.as_deref() == Some(secret) && e.key.as_deref() == Some(name)
    })
}

fn secret_object(build: &str, secret: &str, set: &[NameValue]) -> Result<Change, ApiError> {
    let object = Secret {
        metadata: ObjectMeta {
            name: Some(secret.to_owned()),
            labels: Some(service_labels(build)),
            ..ObjectMeta::default()
        },
        type_: Some("Opaque".to_owned()),
        string_data: Some(
            set.iter()
                .map(|v| (v.name.clone(), v.value.clone()))
                .collect(),
        ),
        ..Secret::default()
    };
    let object = serde_json::to_value(&object).map_err(|e| {
        ApiError::from(Problem::new(
            Kind::Internal,
            format!("Zeabur could not write the Secret of the build variables: {e}"),
        ))
    })?;
    Ok(Change::Create {
        object,
        yaml: None,
        generate: BTreeMap::new(),
        copy_from: None,
    })
}

/// Whether nothing reads `secret` any more once `build` has the options of `form`. A `Build` reads
/// it for its variables or for the credentials of its repository.
fn left_unread(
    secret: &str,
    build: &ZeaburBuilderBuild,
    others: &[ZeaburBuilderBuild],
    form: &BuildOptionsForm,
) -> bool {
    let from_secret = |e: &&ZeaburBuilderEnv| e.secret_name.as_deref() == Some(secret);
    form.set.is_empty()
        && build
            .env
            .iter()
            .filter(from_secret)
            .all(|e| form.removed.contains(&e.name))
        && !others.iter().flat_map(|b| &b.env).any(|e| from_secret(&e))
        && !others
            .iter()
            .chain([build])
            .filter_map(|b| b.credentials.as_ref())
            .any(|c| c.name == secret)
}

/// The changes that give `build` the options of `form`; `others` are the project's other `Build`s.
pub(crate) fn changes_for(
    build: &ZeaburBuilderBuild,
    others: &[ZeaburBuilderBuild],
    form: &BuildOptionsForm,
    exists: bool,
) -> Result<Vec<Change>, ApiError> {
    let secret = variables_name(&build.name);
    let set_names: Vec<&str> = form.set.iter().map(|v| v.name.as_str()).collect();
    let removable = |name: &String| !set_names.contains(&name.as_str());
    let removals = form
        .removed
        .iter()
        .filter(|name| removable(name) && build.env.iter().any(|e| e.name == **name));
    let env: Vec<EnvEdit> = removals
        .map(|name| EnvEdit {
            op: "remove".to_owned(),
            name: name.clone(),
            value: None,
            value_from: None,
        })
        .chain(
            form.set
                .iter()
                .filter(|v| !reads(build, &secret, &v.name))
                .map(|v| EnvEdit {
                    op: "set".to_owned(),
                    name: v.name.clone(),
                    value: None,
                    value_from: Some(EnvValueFrom {
                        secret_name: Some(secret.clone()),
                        config_map_name: None,
                        key: Some(v.name.clone()),
                        field_path: None,
                    }),
                }),
        )
        .collect();
    let directory = clean_path(&form.directory);
    let dockerfile = clean_path(&form.dockerfile);
    let context_dir =
        (directory != build.context_dir.clone().unwrap_or_default()).then_some(directory);
    let dockerfile =
        (dockerfile != build.dockerfile.clone().unwrap_or_default()).then_some(dockerfile);
    let mut changes = Vec::new();
    if context_dir.is_some() || dockerfile.is_some() || !env.is_empty() {
        changes.push(Change::BuildOptions(BuildOptionsChange {
            build: build.name.clone(),
            context_dir,
            dockerfile,
            env,
            fresh_plan: None,
            method: None,
        }));
    }
    let from_secret = |e: &ZeaburBuilderEnv| e.secret_name.as_deref() == Some(secret.as_str());
    let dropped: Vec<&String> = form
        .removed
        .iter()
        .filter(|name| {
            removable(name) && build.env.iter().any(|e| e.name == **name && from_secret(e))
        })
        .collect();
    if exists && !dropped.is_empty() && left_unread(&secret, build, others, form) {
        changes.push(Change::Delete {
            resource: ResourceRef {
                group: String::new(),
                version: "v1".to_owned(),
                resource: "secrets".to_owned(),
            },
            name: secret,
            resource_version: None,
            uid: None,
            owned: false,
            with: None,
        });
    } else if exists && (!form.set.is_empty() || !dropped.is_empty()) {
        let edits = dropped
            .into_iter()
            .map(|key| DataEdit {
                op: "remove".to_owned(),
                key: key.clone(),
                value: None,
            })
            .chain(form.set.iter().map(|v| DataEdit {
                op: "set".to_owned(),
                key: v.name.clone(),
                value: Some(v.value.clone()),
            }))
            .collect();
        changes.push(Change::Data {
            resource_version: None,
            kind: DataKind::Secret,
            name: secret,
            changes: edits,
        });
    } else if !exists && !form.set.is_empty() {
        changes.push(secret_object(&build.name, &secret, &form.set)?);
    }
    Ok(changes)
}

/// The changes to plan to give a `Build` the options of the form, read against the `Build` as it
/// is now. Nothing is written.
#[utoipa::path(post, path = "/api/v1/projects/{project}/builds/{build}/options", tag = "projects",
    operation_id = "previewBuildOptions",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("build" = String, Path, description = "The `Build`'s name")),
    request_body = BuildOptionsForm,
    responses((status = 200, body = Draft), Problems<404>))]
pub(crate) async fn options(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, name)): Path<(String, String)>,
    Json(form): Json<BuildOptionsForm>,
) -> Result<Json<Draft>, ApiError> {
    let missing = || {
        ApiError::from(Problem::new(
            Kind::NotFound,
            format!("Project {project} has no Build named {name}, or you cannot see it."),
        ))
    };
    let Reading::Objects(objects) =
        crate::cluster::modules::read_in(cluster.as_ref(), &BUILDS, Some(&project))
            .await
            .map_err(|e| read_problem(e, &format!("project {project}"), project_read(&project)))?
    else {
        return Err(missing());
    };
    let parsed = zeabur_modules::try_parsed_all(&objects)
        .map_err(|e| ApiError::from(e.into_problem(&format!("project {project}"))))?;
    let mut builds = zeabur_builder::builds(&parsed, Some((state.clock)()));
    let at = builds
        .iter()
        .position(|b| b.name == name)
        .ok_or_else(missing)?;
    let build = builds.swap_remove(at);
    let secret = variables_name(&name);
    let reads = build
        .env
        .iter()
        .any(|e| e.secret_name.as_deref() == Some(secret.as_str()));
    let exists = if form.set.is_empty() && form.removed.is_empty() {
        false
    } else {
        match cluster.find::<Secret>(Some(&project), &secret).await {
            Ok(Some(found)) => {
                reads || made_for(&found.metadata, None, Some((LABEL_SERVICE, &name)))
            }
            Ok(None) => false,
            Err(e) if e.is_refused() => reads,
            Err(e) => {
                return Err(read_problem(
                    e,
                    &format!("Secret {secret}"),
                    get_read("", "secrets", Some(&project), &secret),
                ));
            }
        }
    };
    Ok(Json(Draft::of(changes_for(
        &build, &builds, &form, exists,
    )?)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_modules::zeabur_builder::BuildCredentials;

    use super::*;

    fn build(env: &serde_json::Value, context_dir: Option<&str>) -> ZeaburBuilderBuild {
        let mut source = json!({"type": "git", "git": {"url": "https://example.com/acme/web"}});
        if let Some(dir) = context_dir {
            source["contextDir"] = json!(dir);
        }
        let object = json!({
            "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
            "metadata": {"name": "web", "namespace": "shop"},
            "spec": {"builderRef": "dockerfile", "source": source, "env": env}
        });
        let objects = vec![serde_json::from_value(object).unwrap()];
        zeabur_builder::builds(&zeabur_modules::try_parsed_all(&objects).unwrap(), None).remove(0)
    }

    fn form(set: &[(&str, &str)], removed: &[&str], directory: &str) -> BuildOptionsForm {
        BuildOptionsForm {
            directory: directory.to_owned(),
            dockerfile: String::new(),
            removed: removed.iter().map(|s| (*s).to_owned()).collect(),
            set: set
                .iter()
                .map(|(name, value)| NameValue {
                    name: (*name).to_owned(),
                    value: (*value).to_owned(),
                })
                .collect(),
        }
    }

    #[test]
    fn paths_are_cleaned_as_the_build_takes_them() {
        assert_eq!(clean_path(" ./apps/web/ "), "apps/web");
        assert_eq!(clean_path("/apps"), "apps");
        assert_eq!(clean_path("../a"), "../a");
        assert_eq!(clean_path(".hidden"), ".hidden");
    }

    #[test]
    fn a_form_that_changes_nothing_makes_no_change() {
        let build = build(&json!([]), Some("apps/web"));
        let changes = changes_for(&build, &[], &form(&[], &[], "./apps/web/"), false).unwrap();
        assert_eq!(changes.len(), 0, "{changes:?}");
    }

    #[test]
    fn the_first_variables_make_the_secret_and_wire_the_build_to_it() {
        let build = build(&json!([]), None);
        let changes = changes_for(
            &build,
            &[],
            &form(&[("NPM_TOKEN", "x")], &[], "apps"),
            false,
        )
        .unwrap();
        let [Change::BuildOptions(options), Change::Create { object, .. }] = &changes[..] else {
            panic!("{changes:?}");
        };
        assert_eq!(options.context_dir.as_deref(), Some("apps"));
        assert_eq!(options.env[0].name, "NPM_TOKEN");
        assert_eq!(
            options.env[0]
                .value_from
                .as_ref()
                .and_then(|f| f.secret_name.as_deref()),
            Some("web-build-env")
        );
        assert_eq!(object["metadata"]["name"], "web-build-env");
        assert_eq!(
            object["metadata"]["labels"]["app.kubernetes.io/name"],
            "web"
        );
        assert_eq!(object["stringData"]["NPM_TOKEN"], "x");
    }

    /// Given a build that reads its variables from its Secret, when the last one is removed, then
    /// the Secret goes too, so the next variable makes it again.
    #[test]
    fn the_secret_goes_with_its_last_variable() {
        let mut other = build(&json!([]), None);
        let build = build(
            &json!([
                {"name": "A", "valueFrom": {"secretKeyRef": {"name": "web-build-env", "key": "A"}}},
                {"name": "C", "value": "plain"},
            ]),
            None,
        );
        let last = form(&[], &["A"], "");
        let changes = changes_for(&build, &[], &last, true).unwrap();
        let [
            Change::BuildOptions(_),
            Change::Delete { resource, name, .. },
        ] = &changes[..]
        else {
            panic!("{changes:?}");
        };
        assert_eq!(
            (resource.resource.as_str(), name.as_str()),
            ("secrets", "web-build-env")
        );

        // Another `Build` that reads the Secret keeps it.
        let changes = changes_for(&build, std::slice::from_ref(&build), &last, true).unwrap();
        assert!(
            matches!(&changes[..], [_, Change::Data { .. }]),
            "{changes:?}"
        );
        // So does one that reads its repository's credentials from it.
        other.credentials = Some(BuildCredentials {
            name: "web-build-env".to_owned(),
            own: false,
        });
        let changes = changes_for(&build, &[other], &last, true).unwrap();
        assert!(
            matches!(&changes[..], [_, Change::Data { .. }]),
            "{changes:?}"
        );
        // So does a variable that takes the place of the last one.
        let changes = changes_for(&build, &[], &form(&[("B", "x")], &["A"], ""), true).unwrap();
        assert!(
            matches!(&changes[..], [_, Change::Data { .. }]),
            "{changes:?}"
        );
    }

    #[test]
    fn a_secret_the_build_reads_gets_the_values_and_drops_the_removed_keys() {
        let build = build(
            &json!([
                {"name": "A", "valueFrom": {"secretKeyRef": {"name": "web-build-env", "key": "A"}}},
                {"name": "B", "valueFrom": {"secretKeyRef": {"name": "web-build-env", "key": "B"}}},
                {"name": "C", "value": "plain"},
            ]),
            None,
        );
        let changes = changes_for(
            &build,
            &[],
            &form(&[("A", "new")], &["B", "C", "Z"], ""),
            true,
        )
        .unwrap();
        let [
            Change::BuildOptions(options),
            Change::Data {
                name,
                changes: edits,
                ..
            },
        ] = &changes[..]
        else {
            panic!("{changes:?}");
        };
        let removed: Vec<_> = options
            .env
            .iter()
            .map(|e| (e.op.as_str(), e.name.as_str()))
            .collect();
        assert_eq!(removed, [("remove", "B"), ("remove", "C")]);
        assert_eq!(name, "web-build-env");
        let edits: Vec<_> = edits
            .iter()
            .map(|e| (e.op.as_str(), e.key.as_str()))
            .collect();
        assert_eq!(edits, [("remove", "B"), ("set", "A")]);
    }
}
