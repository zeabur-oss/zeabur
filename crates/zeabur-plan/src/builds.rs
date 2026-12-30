//! The planner for a service's image and its Zeabur Builder `Build` [builder]: deploying an
//! image, building again, and handing new images to Keel [keel].
//!
//! - **Deploying** sets one container's `image`, which replaces the workload's pods like any
//!   template change.
//! - **Building again** sets the `Build`'s `builder.zeabur.com/rebuild` annotation to the time of
//!   the plan; the controller builds the ref's current commit when the value is new.
//! - **Uploading a folder** to a `Build` with an `archive` source takes two plans. Asking for an
//!   upload token sets the `builder.zeabur.com/upload-token-request` annotation to a value the
//!   client chooses; the controller answers in `status.uploadToken` and writes the token to a
//!   Secret. After the client has pushed the folder, naming its digest sets
//!   `spec.source.archive.digest`, which builds it.
//! - **Updating automatically** writes Keel's annotations on the workload's own metadata. For new
//!   builds, `keel.sh/policy: force`, so Keel moves it to whatever tag it is told of, and a `keel`
//!   target in the `Build`'s `spec.notify`, so the controller tells Keel of each image it pushes.
//!   For an image from a registry, a version policy (`patch`, `minor`, `major`, or `force` with
//!   `keel.sh/match-tag` for a new image under the same tag), `keel.sh/trigger: poll` and a
//!   `keel.sh/pollSchedule`, hourly or once a day or week. Turning it off removes the annotations
//!   and leaves the target: Keel ignores images no workload opts in for, and another service may
//!   still use it.
//! - **Build options** set the `Build`'s builder, directory and Dockerfile, and edit `spec.env`.
//!   Zeabur Builder passes each variable to the build as a `BuildKit` secret, never as a build
//!   argument, so a value does not stay in the image. A value from a Secret names the Secret and
//!   the key. For the `agent` builder, `builder.zeabur.com/plan: fresh` has every run ask the model
//!   for a new Dockerfile; without it a run builds the one an earlier run saved.
//!
//! [builder]: https://github.com/zeabur-oss/builder
//! [keel]: https://keel.sh/docs/#policies

use serde::Deserialize;
use serde_json::{Value, json};
use zeabur_builder_api::annotations::{PLAN, PLAN_FRESH, REBUILD, UPLOAD_TOKEN_REQUEST};
use zeabur_builder_api::build::{
    ArchiveSource, Build, EnvVar, EnvVarSource, MAX_ENV, MAX_PATH, MAX_UPLOAD_REQUEST,
    NotifyTarget, NotifyType, SourceKind,
};
use zeabur_builder_api::common::SecretKeyRef;
use zeabur_model::{
    ImagePolicy, KEEL_ANNOTATIONS, KEEL_POLL, UpdateWindow, WorkloadKind, WorkloadRef,
};
pub use zeabur_model::{KEEL_FORCE, KEEL_POLICY};

use crate::change::{BuildMethod, BuildOptionsChange, Target, Update};
use crate::checks::ResourceRef;
use crate::json::{add, pointer, remove, replace, test};
use crate::plan::{ErrorKind, PlanError, Planner, error, to_json, workload_json, workload_target};
use crate::project::set_key;
use crate::rules::{EnvEdit, validate_env};

/// The API group of Zeabur Builder's resources.
pub const BUILDER_GROUP: &str = zeabur_builder_api::GROUP;
/// Their version.
pub const BUILDER_VERSION: &str = "v1alpha1";

/// Whether `digest` is a SHA-256 digest in the form the `Build` takes.
#[must_use]
pub fn archive_digest_valid(digest: &str) -> bool {
    digest.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// The values of [`KEEL_ANNOTATIONS`] that `update` writes, in that order; `None` removes one.
fn keel_annotations(update: &Update) -> [Option<String>; 4] {
    match update {
        Update::Off => [None, None, None, None],
        Update::NewBuilds { .. } => [Some(KEEL_FORCE.to_owned()), None, None, None],
        Update::Image { policy, window } => {
            let (policy, match_tag) = policy.annotation();
            [
                Some(policy.to_owned()),
                Some(KEEL_POLL.to_owned()),
                Some(UpdateWindow::schedule(*window)),
                match_tag.then(|| "true".to_owned()),
            ]
        }
    }
}

fn unchanged_update(reference: &WorkloadRef) -> PlanError {
    error(
        ErrorKind::BadRequest,
        "unchanged",
        format!(
            "{} {} is already updated this way.",
            reference.kind.as_str(),
            reference.name
        ),
    )
}
/// Longest path the `Build` takes for its directory and Dockerfile.
pub const MAX_BUILD_PATH: usize = MAX_PATH;

/// A build path as the `Build`'s schema writes it
/// ([`zeabur_builder_api::build::RELATIVE_PATH_PATTERN`]), empty allowed, for the API's
/// description.
pub const BUILD_PATH_PATTERN: &str =
    "^([A-Za-z0-9_@+-][A-Za-z0-9._@+-]*(/[A-Za-z0-9_@+-][A-Za-z0-9._@+-]*)*)?$";

/// Whether `path` is a relative path that the `Build` accepts: no segment starts with `.`, so
/// the path cannot climb out with `..`.
pub(crate) fn build_path(path: &str) -> bool {
    path.len() <= MAX_BUILD_PATH
        && path.split('/').all(|segment| {
            segment
                .bytes()
                .next()
                .is_some_and(|first| first != b'.' && path_byte(first))
                && segment.bytes().all(path_byte)
        })
}

/// Refuses an upload token request that the `Build` does not take.
pub(crate) fn check_upload_request(request: &str) -> Result<(), PlanError> {
    if request.is_empty()
        || request.len() > MAX_UPLOAD_REQUEST
        || !request
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(error(
            ErrorKind::BadRequest,
            "invalid_request",
            "The upload request must be 1 to 63 letters, digits, dots, dashes or underscores.",
        ));
    }
    Ok(())
}

const fn path_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'@' | b'+' | b'-')
}

/// The `builds` resource.
#[must_use]
pub fn builds() -> ResourceRef {
    ResourceRef {
        group: BUILDER_GROUP.to_owned(),
        version: BUILDER_VERSION.to_owned(),
        resource: "builds".to_owned(),
    }
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl Planner<'_> {
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn image(
        &mut self,
        reference: &WorkloadRef,
        container: Option<&str>,
        image: &str,
    ) -> Result<(), PlanError> {
        let image = image.trim();
        if image.is_empty() || image.chars().any(char::is_whitespace) {
            return Err(error(
                ErrorKind::BadRequest,
                "invalid_image",
                "The image reference is not valid.",
            ));
        }
        let found = self.editable_workload(reference)?;
        let target = self.container(found, reference, container)?;
        let (index, container_pointer) = self.container_slot(found, &target)?;
        let path = format!("{container_pointer}/image");
        let before = self.current(index).pointer(&path).cloned();
        if before.as_ref().and_then(Value::as_str) == Some(image) {
            return Err(error(
                ErrorKind::BadRequest,
                "unchanged",
                format!("Container {} already runs {image}.", target.name),
            ));
        }
        let operations = before.map_or_else(
            || vec![add(&path, json!(image))],
            |before| vec![test(&path, before), replace(&path, json!(image))],
        );
        self.patch(index, operations)
    }

    /// The working copy of `Build` `name`, read for the plan.
    pub(crate) fn build(&mut self, name: &str) -> Result<usize, PlanError> {
        let resource = builds();
        let Some(object) = self
            .input
            .reads
            .objects
            .iter()
            .find(|f| f.resource == resource && f.name == name)
            .map(|f| f.object.clone())
        else {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_build",
                format!("There is no Build named {name}."),
            ));
        };
        Ok(self.working(
            Target {
                api_version: resource.api_version(),
                kind: "Build".to_owned(),
                plural: resource.resource,
                name: name.to_owned(),
            },
            object,
        ))
    }

    pub(crate) fn rebuild(&mut self, name: &str) -> Result<(), PlanError> {
        let index = self.build(name)?;
        let build = self.typed_build(index)?;
        if matches!(&build.spec.source.kind, SourceKind::Archive { archive } if archive.digest.is_none())
        {
            return Err(error(
                ErrorKind::BadRequest,
                "upload_required",
                format!("Upload a folder to {name} before building again."),
            ));
        }
        let current = self.current(index);
        let path = pointer(&["metadata", "annotations", REBUILD]);
        let now = self.input.now;
        let operations = annotation(&build, REBUILD).map_or_else(
            || set_key(current, "annotations", REBUILD, now),
            |before| vec![test(&path, json!(before)), replace(&path, json!(now))],
        );
        self.patch(index, operations)
    }

    /// The working copy of the `Build` at `index`, as Zeabur Builder's type.
    fn typed_build(&self, index: usize) -> Result<Build, PlanError> {
        Build::deserialize(self.current(index))
            .map_err(|e| error(ErrorKind::Invalid, "unreadable_build", e.to_string()))
    }

    /// The `Build` named `name` and its archive; it must take its source from an uploaded
    /// archive.
    fn archive_build(&mut self, name: &str) -> Result<(usize, Build, ArchiveSource), PlanError> {
        let index = self.build(name)?;
        let build = self.typed_build(index)?;
        let SourceKind::Archive { archive } = build.spec.source.kind.clone() else {
            return Err(error(
                ErrorKind::BadRequest,
                "not_an_upload",
                format!("Build {name} does not build an uploaded folder."),
            ));
        };
        Ok((index, build, archive))
    }

    pub(crate) fn upload_token(&mut self, name: &str, request: &str) -> Result<(), PlanError> {
        check_upload_request(request)?;
        let (index, build, _) = self.archive_build(name)?;
        let path = pointer(&["metadata", "annotations", UPLOAD_TOKEN_REQUEST]);
        let current = self.current(index);
        let before = annotation(&build, UPLOAD_TOKEN_REQUEST);
        if before == Some(request) {
            return Err(error(
                ErrorKind::BadRequest,
                "unchanged",
                format!("Build {name} was already asked for this upload."),
            ));
        }
        let operations = before.map_or_else(
            || set_key(current, "annotations", UPLOAD_TOKEN_REQUEST, request),
            |before| vec![test(&path, json!(before)), replace(&path, json!(request))],
        );
        self.patch(index, operations)
    }

    pub(crate) fn archive_digest(
        &mut self,
        name: &str,
        digest: &str,
        request: &str,
    ) -> Result<(), PlanError> {
        if !archive_digest_valid(digest) {
            return Err(error(
                ErrorKind::BadRequest,
                "invalid_digest",
                "The digest must be sha256: and 64 lower-case hexadecimal digits.",
            ));
        }
        check_upload_request(request)?;
        let (index, build, archive) = self.archive_build(name)?;
        if annotation(&build, UPLOAD_TOKEN_REQUEST) != Some(request) {
            return Err(error(
                ErrorKind::Conflict,
                "stale_upload",
                format!("Build {name} no longer requests this upload."),
            ));
        }
        // A new request can leave the Build's generation unchanged.
        let mut operations = vec![test(
            &pointer(&["metadata", "annotations", UPLOAD_TOKEN_REQUEST]),
            json!(request),
        )];
        let path = pointer(&["spec", "source", "archive", "digest"]);
        // `archive` is optional in the CRD: `{type: archive}` alone waits for an upload. It holds
        // only `digest`, so an `add` of the whole of it sets the digest whether it is there or not.
        match archive.digest {
            Some(before) if before == digest => {
                return Err(error(
                    ErrorKind::BadRequest,
                    "unchanged",
                    format!("Build {name} already builds this upload."),
                ));
            }
            Some(before) => {
                operations.extend([test(&path, json!(before)), replace(&path, json!(digest))]);
            }
            None => operations.push(add("/spec/source/archive", json!({ "digest": digest }))),
        }
        self.patch(index, operations)
    }

    pub(crate) fn auto_update(
        &mut self,
        reference: &WorkloadRef,
        update: &Update,
    ) -> Result<(), PlanError> {
        let mut changed = self.write_keel(reference, update)?;
        if let Update::NewBuilds { build, webhook } = update {
            changed |= self.notify_keel(build, webhook)?;
        }
        if !changed {
            return Err(unchanged_update(reference));
        }
        Ok(())
    }

    /// Check the images after all changes to the workload.
    pub(crate) fn check_image_policy(
        &self,
        reference: &WorkloadRef,
        policy: ImagePolicy,
    ) -> Result<(), PlanError> {
        let target = workload_target(self.workload(reference)?);
        let Some(working) = self
            .objects
            .iter()
            .find(|o| o.target == target && !o.deleted)
        else {
            return Ok(());
        };
        let containers = crate::json::list_at::<k8s_openapi::api::core::v1::Container>(
            &working.current,
            "/spec/template/spec/containers",
        )?;
        let images = containers.iter().filter_map(|c| c.image.as_deref());
        if !ImagePolicy::allowed(images).contains(&policy) {
            return Err(error(
                ErrorKind::BadRequest,
                "policy_not_allowed",
                format!(
                    "The image tags of {} {} do not allow this update policy.",
                    reference.kind.as_str(),
                    reference.name
                ),
            ));
        }
        Ok(())
    }

    /// Writes the Keel annotations `update` asks for on the workload; returns whether any
    /// changed. A `Build`'s notify target is the caller's.
    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn write_keel(
        &mut self,
        reference: &WorkloadRef,
        update: &Update,
    ) -> Result<bool, PlanError> {
        let found = self.workload(reference)?;
        if matches!(found.kind(), WorkloadKind::Job | WorkloadKind::CronJob) {
            return Err(error(
                ErrorKind::Invalid,
                "not_updatable",
                format!(
                    "{} {} runs to completion; Keel updates only long-running workloads.",
                    reference.kind.as_str(),
                    reference.name
                ),
            ));
        }
        Self::refuse_managed(found.meta(), reference.kind.as_str(), &reference.name)?;
        if let Update::Image {
            window: Some(w), ..
        } = update
            && w.hour > 23
        {
            return Err(error(
                ErrorKind::BadRequest,
                "invalid_window",
                "The hour of the update window must be 0 to 23.",
            ));
        }
        let index = self.working(workload_target(found), workload_json(found)?);
        let wanted = keel_annotations(update);
        let mut changed = false;
        for (key, value) in KEEL_ANNOTATIONS.into_iter().zip(wanted) {
            let current = self.current(index);
            let path = pointer(&["metadata", "annotations", key]);
            let before = current.pointer(&path).cloned();
            let operations = match (before, value) {
                (Some(before), Some(value)) if before.as_str() == Some(value.as_str()) => continue,
                (Some(before), Some(value)) => {
                    vec![test(&path, before), replace(&path, json!(value))]
                }
                (None, Some(value)) => set_key(current, "annotations", key, &value),
                (Some(before), None) => vec![test(&path, before), remove(&path)],
                (None, None) => continue,
            };
            self.patch(index, operations)?;
            changed = true;
        }
        Ok(changed)
    }

    /// Adds a `keel` target for `webhook` to the `Build`'s `spec.notify`, unless one is there.
    pub(crate) fn notify_keel(&mut self, name: &str, webhook: &str) -> Result<bool, PlanError> {
        let url = webhook.trim();
        if url.is_empty() {
            return Err(error(
                ErrorKind::BadRequest,
                "webhook_required",
                "Name Keel's webhook to tell it of new images.",
            ));
        }
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(error(
                ErrorKind::BadRequest,
                "invalid_webhook",
                "Keel's webhook must be an http or https URL.",
            ));
        }
        let index = self.build(name)?;
        let targets = self.typed_build(index)?.spec.notify;
        if targets
            .iter()
            .any(|t| t.kind == NotifyType::Keel && t.url == url)
        {
            return Ok(false);
        }
        let entry = to_json(&NotifyTarget {
            kind: NotifyType::Keel,
            url: url.to_owned(),
            secret_ref: None,
        })?;
        let operation = if targets.is_empty() {
            add("/spec/notify", Value::Array(vec![entry]))
        } else {
            add("/spec/notify/-", entry)
        };
        self.patch(index, vec![operation])?;
        Ok(true)
    }

    pub(crate) fn build_options(&mut self, change: &BuildOptionsChange) -> Result<(), PlanError> {
        if change.context_dir.is_none()
            && change.dockerfile.is_none()
            && change.env.is_empty()
            && change.fresh_plan.is_none()
            && change.method.is_none()
        {
            return Err(error(
                ErrorKind::BadRequest,
                "no_changes",
                "Nothing to change.",
            ));
        }
        for path in [&change.context_dir, &change.dockerfile]
            .into_iter()
            .flatten()
        {
            let path = path.trim();
            if !path.is_empty() && !build_path(path) {
                return Err(error(
                    ErrorKind::BadRequest,
                    "invalid_path",
                    format!("{path} is not a relative path inside the repository."),
                ));
            }
        }
        if !change.env.is_empty() {
            validate_env(&change.env)
                .map_err(|r| error(ErrorKind::BadRequest, &r.0, "The variables are not valid."))?;
        }
        if change.env.iter().any(|e| {
            e.value_from.as_ref().is_some_and(|from| {
                from.secret_name.is_none()
                    || from.config_map_name.is_some()
                    || from.field_path.is_some()
            })
        }) {
            return Err(error(
                ErrorKind::BadRequest,
                "unsupported_env_source",
                "A build variable reads its value only from a Secret key.",
            ));
        }
        let index = self.build(&change.build)?;
        let before = self.current(index).clone();
        for (field, value) in [
            (SourcePath::ContextDir, &change.context_dir),
            (SourcePath::Dockerfile, &change.dockerfile),
        ] {
            if let Some(value) = value {
                self.build_path_field(index, field, value.trim())?;
            }
        }
        for edit in &change.env {
            self.build_env(index, &change.build, edit)?;
        }
        if let Some(fresh) = change.fresh_plan {
            self.fresh_plan(index, fresh)?;
        }
        if let Some(method) = change.method {
            self.build_method(index, method)?;
        }
        if self.typed_build(index)?.spec.env.len() > MAX_ENV {
            return Err(error(
                ErrorKind::BadRequest,
                "too_many_variables",
                format!("A Build takes at most {MAX_ENV} build variables."),
            ));
        }
        if *self.current(index) == before {
            return Err(error(
                ErrorKind::BadRequest,
                "unchanged",
                format!("Build {} already builds this way.", change.build),
            ));
        }
        Ok(())
    }

    /// Sets [`PLAN`] to [`PLAN_FRESH`], which has every run of an `agent` `Build` ask the model
    /// for a new Dockerfile, or removes it.
    fn fresh_plan(&mut self, index: usize, fresh: bool) -> Result<(), PlanError> {
        let path = pointer(&["metadata", "annotations", PLAN]);
        let build = self.typed_build(index)?;
        let current = self.current(index);
        let operations = match (annotation(&build, PLAN), fresh) {
            (Some(PLAN_FRESH), true) | (None, false) => return Ok(()),
            (Some(before), true) => vec![
                test(&path, json!(before)),
                replace(&path, json!(PLAN_FRESH)),
            ],
            (None, true) => set_key(current, "annotations", PLAN, PLAN_FRESH),
            (Some(before), false) => vec![test(&path, json!(before)), remove(&path)],
        };
        self.patch(index, operations)
    }

    fn build_method(&mut self, index: usize, method: BuildMethod) -> Result<(), PlanError> {
        let before = self.typed_build(index)?.spec.builder_ref;
        if before == method.builder_ref() {
            return Ok(());
        }
        let path = "/spec/builderRef";
        self.patch(
            index,
            vec![
                test(path, json!(before)),
                replace(path, json!(method.builder_ref())),
            ],
        )
    }

    /// Sets `spec.source.<field>` to `value`, or removes it when `value` is empty.
    fn build_path_field(
        &mut self,
        index: usize,
        field: SourcePath,
        value: &str,
    ) -> Result<(), PlanError> {
        let source = self.typed_build(index)?.spec.source;
        let (name, before) = match field {
            SourcePath::ContextDir => ("contextDir", source.context_dir),
            SourcePath::Dockerfile => ("dockerfile", source.dockerfile),
        };
        let path = pointer(&["spec", "source", name]);
        let operations = match before {
            Some(before) if before == value => return Ok(()),
            Some(before) if value.is_empty() => vec![test(&path, json!(before)), remove(&path)],
            Some(before) => vec![test(&path, json!(before)), replace(&path, json!(value))],
            None if value.is_empty() => return Ok(()),
            None => vec![add(&path, json!(value))],
        };
        self.patch(index, operations)
    }

    pub(crate) fn build_env(
        &mut self,
        index: usize,
        build: &str,
        edit: &EnvEdit,
    ) -> Result<(), PlanError> {
        let env = self.typed_build(index)?.spec.env;
        let existing = env.iter().position(|e| e.name == edit.name);
        let entry = to_json(&build_variable(edit))?;
        let operations = match (edit.op.as_str(), existing) {
            ("set", Some(at)) => {
                let at = format!("/spec/env/{at}");
                vec![
                    test(&format!("{at}/name"), json!(edit.name)),
                    replace(&at, entry),
                ]
            }
            ("set", None) if !env.is_empty() => vec![add("/spec/env/-", entry)],
            ("set", None) => vec![add("/spec/env", Value::Array(vec![entry]))],
            (_, Some(at)) => {
                let entry = format!("/spec/env/{at}");
                vec![
                    test(&format!("{entry}/name"), json!(edit.name)),
                    remove(&entry),
                ]
            }
            (_, None) => {
                return Err(error(
                    ErrorKind::NotFound,
                    "unknown_env_var",
                    format!("Build {build} has no variable {}.", edit.name),
                ));
            }
        };
        self.patch(index, operations)
    }
}

/// A build variable as `edit` sets it: a literal value, or a key of a Secret.
fn build_variable(edit: &EnvEdit) -> EnvVar {
    let from = edit.value_from.as_ref().map(|from| EnvVarSource {
        secret_key_ref: SecretKeyRef {
            name: from.secret_name.clone().unwrap_or_default(),
            key: from.key.clone().unwrap_or_default(),
        },
    });
    EnvVar {
        name: edit.name.clone(),
        value: from
            .is_none()
            .then(|| edit.value.clone().unwrap_or_default()),
        value_from: from,
    }
}

/// A path field of a `Build`'s `spec.source`.
#[derive(Clone, Copy)]
enum SourcePath {
    ContextDir,
    Dockerfile,
}

/// The annotation `key` of `build`.
fn annotation<'a>(build: &'a Build, key: &str) -> Option<&'a str> {
    build
        .metadata
        .annotations
        .as_ref()?
        .get(key)
        .map(String::as_str)
}

#[cfg(test)]
mod tests {
    use zeabur_builder_api::build::RELATIVE_PATH_PATTERN;

    use super::*;

    #[test]
    fn the_path_pattern_is_the_builds_with_the_empty_path() {
        let path = RELATIVE_PATH_PATTERN
            .strip_prefix('^')
            .and_then(|p| p.strip_suffix('$'))
            .unwrap();
        assert_eq!(BUILD_PATH_PATTERN, format!("^({path})?$"));
    }

    #[test]
    fn the_path_pattern_says_what_the_check_does() {
        let pattern = regex::Regex::new(BUILD_PATH_PATTERN).unwrap();
        let paths = [
            "apps/web",
            "Dockerfile",
            "a@b+c-d_e.f",
            "../etc",
            "apps/.git",
            ".env",
            "apps//web",
            "apps/web/",
            "a b",
        ];
        for path in paths {
            assert_eq!(pattern.is_match(path), build_path(path), "{path:?}");
        }
        assert!(pattern.is_match(""));
    }
}
