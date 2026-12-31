//! The planner for a service's image and its Zeabur Builder `Build` [builder]: deploying an
//! image, building again, and handing new images to Keel [keel].
//!
//! - **Deploying** sets one container's `image`, which replaces the workload's pods like any
//!   template change.
//! - **Building again** creates a `BuildRun`. For a Git source it names no commit: the controller
//!   builds the newest one of the ref. For an uploaded folder it names the digest of the last
//!   upload.
//! - **Uploading a folder** to a `Build` with an `archive` source creates a `BuildRun` without a
//!   revision. The controller says in its `status.upload` where the folder goes and which Secret
//!   has the token, and builds once the registry has the folder.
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
//!   argument, so a value does not stay in the image. The values are in a Secret,
//!   `<build>-build-env`. A key goes when no `Build` reads it any more, and the Secret when no
//!   `Build` reads it.
//!
//! [builder]: https://github.com/zeabur-oss/builder
//! [keel]: https://keel.sh/docs/#policies

use serde::Deserialize;
use serde_json::{Value, json};
use zeabur_builder_api::build::{
    Build, EnvVar, EnvVarSource, MAX_ENV, MAX_PATH, NotifyTarget, NotifyType, SourceKind,
};
use zeabur_builder_api::build_run::{self, BuildRun, BuildRunSpec, Trigger};
use zeabur_builder_api::common::SecretKeyRef;
use zeabur_builder_api::labels;
use zeabur_model::image::Reference;
use zeabur_model::{
    ImagePolicy, KEEL_ANNOTATIONS, KEEL_POLL, UpdateWindow, WorkloadKind, WorkloadRef,
};
pub use zeabur_model::{KEEL_FORCE, KEEL_POLICY};

use crate::change::{BuildMethod, BuildOptionsChange, CachePolicy, Target, Update};
use crate::checks::ResourceRef;
use crate::json::{add, pointer, remove, replace, test};
use crate::plan::{ErrorKind, PlanError, Planner, error, to_json, workload_json, workload_target};
use crate::project::set_key;
use crate::rules::{EnvEdit, EnvSet, EnvSource, SecretValueFrom, validate_env};
use crate::tasks::manual_name;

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
        ErrorKind::Unchanged,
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

/// `object` as Zeabur Builder's `Build`.
#[expect(
    clippy::disallowed_types,
    reason = "a plan reads each object as the cluster has it"
)]
fn typed(object: &Value) -> Result<Build, PlanError> {
    Build::deserialize(object)
        .map_err(|e| error(ErrorKind::Invalid, "unreadable_build", e.to_string()))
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
        if Reference::parse(image).is_none() {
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
                ErrorKind::Unchanged,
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

    /// The `Build` `name` as the cluster has it.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan reads each object as the cluster has it"
    )]
    pub(crate) fn served_build(&self, name: &str) -> Result<&Value, PlanError> {
        let resource = builds();
        self.input
            .reads
            .objects
            .iter()
            .find(|f| f.resource == resource && f.name == name)
            .map(|f| &f.object)
            .ok_or_else(|| {
                error(
                    ErrorKind::NotFound,
                    "unknown_build",
                    format!("There is no Build named {name}."),
                )
            })
    }

    /// The working copy of `Build` `name`, read for the plan.
    pub(crate) fn build(&mut self, name: &str) -> Result<usize, PlanError> {
        let resource = builds();
        let object = self.served_build(name)?.clone();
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

    pub(crate) fn rebuild(&mut self, name: &str, cache: CachePolicy) -> Result<(), PlanError> {
        let build = typed(self.served_build(name)?)?;
        let revision = match &build.spec.source.kind {
            SourceKind::Git { .. } => None,
            SourceKind::Archive => Some(uploaded(&build).ok_or_else(|| {
                error(
                    ErrorKind::BadRequest,
                    "upload_required",
                    format!("Upload a folder to {name} before building again."),
                )
            })?),
        };
        self.start_run(name, revision.map(str::to_owned), cache)
    }

    pub(crate) fn upload(&mut self, name: &str) -> Result<(), PlanError> {
        if !matches!(
            typed(self.served_build(name)?)?.spec.source.kind,
            SourceKind::Archive
        ) {
            return Err(error(
                ErrorKind::BadRequest,
                "not_an_upload",
                format!("Build {name} does not build an uploaded folder."),
            ));
        }
        self.start_run(name, None, CachePolicy::Use)
    }

    /// Creates a `BuildRun` of the `Build` `name`.
    pub(crate) fn start_run(
        &mut self,
        name: &str,
        revision: Option<String>,
        cache: CachePolicy,
    ) -> Result<(), PlanError> {
        let run = manual_name(name, self.input.now);
        let mut body = BuildRun::new(
            &run,
            BuildRunSpec {
                build_ref: name.to_owned(),
                revision,
                git_ref: None,
                trigger: Some(Trigger::Manual),
                cache_policy: match cache {
                    CachePolicy::Use => build_run::CachePolicy::Use,
                    CachePolicy::Ignore => build_run::CachePolicy::Ignore,
                },
            },
        );
        body.metadata.namespace = Some(self.input.snapshot.namespace.clone());
        body.metadata.labels = Some([(labels::BUILD.to_owned(), name.to_owned())].into());
        let target = Target {
            api_version: builds().api_version(),
            kind: "BuildRun".to_owned(),
            plural: "buildruns".to_owned(),
            name: run,
        };
        self.created(target, &body)
    }

    /// The working copy of the `Build` at `index`, as Zeabur Builder's type.
    fn typed_build(&self, index: usize) -> Result<Build, PlanError> {
        typed(self.current(index))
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

    pub(crate) fn build_options(
        &mut self,
        change: &BuildOptionsChange,
        order: usize,
    ) -> Result<(), PlanError> {
        if change.context_dir.is_none()
            && change.dockerfile.is_none()
            && change.env.is_empty()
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
        let wrote_secret = self.edit_build_env(index, &change.build, &change.env, order)?;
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
        if !wrote_secret && *self.current(index) == before {
            return Err(error(
                ErrorKind::Unchanged,
                "unchanged",
                format!("Build {} already builds this way.", change.build),
            ));
        }
        Ok(())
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
        edit: &EnvEdit<SecretValueFrom>,
    ) -> Result<(), PlanError> {
        let env = self.typed_build(index)?.spec.env;
        let existing = env.iter().position(|e| e.name == *edit.name());
        let named = |entry: &str| test(&format!("{entry}/name"), json!(edit.name()));
        let operations = match (edit, existing) {
            (EnvEdit::Set(set), Some(at)) => {
                if env.get(at) == Some(&build_variable(set)) {
                    return Ok(());
                }
                let entry = format!("/spec/env/{at}");
                vec![
                    named(&entry),
                    replace(&entry, to_json(&build_variable(set))?),
                ]
            }
            (EnvEdit::Set(set), None) => {
                let entry = to_json(&build_variable(set))?;
                vec![if env.is_empty() {
                    add("/spec/env", Value::Array(vec![entry]))
                } else {
                    add("/spec/env/-", entry)
                }]
            }
            (EnvEdit::Remove { .. }, Some(at)) => {
                let entry = format!("/spec/env/{at}");
                vec![named(&entry), remove(&entry)]
            }
            (EnvEdit::Remove { name }, None) => {
                return Err(error(
                    ErrorKind::NotFound,
                    "unknown_env_var",
                    format!("Build {build} has no variable {name}."),
                ));
            }
        };
        self.patch(index, operations)
    }
}

/// A build variable as `set` gives it.
fn build_variable(set: &EnvSet<SecretValueFrom>) -> EnvVar {
    let (value, value_from) = match &set.source {
        EnvSource::Value(value) => (Some(value.clone()), None),
        EnvSource::ValueFrom(SecretValueFrom { secret_key_ref }) => (
            None,
            Some(EnvVarSource {
                secret_key_ref: SecretKeyRef {
                    name: secret_key_ref.name.clone(),
                    key: secret_key_ref.key.clone(),
                },
            }),
        ),
    };
    EnvVar {
        name: set.name.clone(),
        value,
        value_from,
    }
}

/// A path field of a `Build`'s `spec.source`.
#[derive(Clone, Copy)]
enum SourcePath {
    ContextDir,
    Dockerfile,
}

/// The digest of the folder uploaded last to `build`.
fn uploaded(build: &Build) -> Option<&str> {
    let revision = build.status.as_ref()?.source.revision.as_deref()?;
    // The status can still name a commit of the Git source the Build had before.
    archive_digest_valid(revision).then_some(revision)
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
