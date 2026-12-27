//! Variables a container reads from a ConfigMap or Secret that several services share.
//!
//! A single key is an `env[].valueFrom` entry, which [`Change::Env`] already writes. Every key is
//! an `envFrom` entry [env-from], which this module adds or removes. `envFrom` is an atomic list
//! for server-side apply, so the whole list is claimed. Kubernetes reads the keys when a container
//! starts, so the pods are replaced.
//!
//! [`Change::Env`]: crate::Change::Env
//! [env-from]: https://kubernetes.io/docs/tasks/inject-data-application/distribute-credentials-secure/#configure-all-key-value-pairs-in-a-secret-as-container-environment-variables

use k8s_openapi::api::core::v1::{ConfigMap, EnvFromSource, Secret};
use serde_json::json;

use crate::change::{DataKind, EnvImportChange};
use crate::json::{add, read_at, remove, test};
use crate::plan::{ErrorKind, PlanError, Planner, error};

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl Planner<'_> {
    pub(crate) fn env_import(&mut self, change: &EnvImportChange) -> Result<(), PlanError> {
        let reference = &change.workload;
        let found = self.editable_workload(reference)?;
        let target = self.container(found, reference, change.container.as_deref())?;
        let (field, kind) = match change.kind {
            DataKind::ConfigMap => ("configMapRef", "ConfigMap"),
            DataKind::Secret => ("secretRef", "Secret"),
        };
        if !change.remove && !self.data_exists(change.kind, &change.name) {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_object",
                format!("There is no {kind} named {}.", change.name),
            ));
        }
        let (index, slot) = self.container_slot(found, &target)?;
        let container = target.name;
        let list = format!("{slot}/envFrom");
        let entries = read_at::<Vec<EnvFromSource>>(self.current(index), &list)?;
        let at = entries.as_ref().and_then(|e| {
            e.iter().position(|entry| {
                let named = match change.kind {
                    DataKind::ConfigMap => entry.config_map_ref.as_ref().map(|r| &r.name),
                    DataKind::Secret => entry.secret_ref.as_ref().map(|r| &r.name),
                };
                named == Some(&change.name)
            })
        });
        let operations = match (change.remove, at, entries.is_some()) {
            (false, Some(_), _) => {
                return Err(error(
                    ErrorKind::Conflict,
                    "already_imported",
                    format!(
                        "Container {container} already reads every key of {kind} {}.",
                        change.name
                    ),
                ));
            }
            (false, None, true) => {
                vec![add(
                    &format!("{list}/-"),
                    json!({field: {"name": change.name}}),
                )]
            }
            (false, None, false) => vec![add(&list, json!([{field: {"name": change.name}}]))],
            (true, Some(at), _) => vec![
                test(&format!("{list}/{at}/{field}/name"), json!(change.name)),
                remove(&format!("{list}/{at}")),
            ],
            (true, None, _) => {
                return Err(error(
                    ErrorKind::NotFound,
                    "not_imported",
                    format!(
                        "Container {container} does not read every key of {kind} {}.",
                        change.name
                    ),
                ));
            }
        };
        self.patch(index, operations)
    }

    /// The ConfigMap or Secret is in the project, or a `create` of this plan makes it.
    fn data_exists(&self, kind: DataKind, name: &str) -> bool {
        let named = |meta: &k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta| {
            meta.name.as_deref() == Some(name)
        };
        // k8s-openapi refuses an object of another apiVersion or kind.
        let requested = self.requested.iter().any(|object| match kind {
            DataKind::ConfigMap => serde_json::from_value::<ConfigMap>(object.clone())
                .is_ok_and(|c| named(&c.metadata)),
            DataKind::Secret => {
                serde_json::from_value::<Secret>(object.clone()).is_ok_and(|s| named(&s.metadata))
            }
        });
        requested
            || match kind {
                DataKind::ConfigMap => self
                    .input
                    .snapshot
                    .config_maps
                    .iter()
                    .any(|c| named(&c.metadata)),
                DataKind::Secret => self
                    .input
                    .snapshot
                    .secrets
                    .iter()
                    .any(|s| named(&s.metadata)),
            }
    }
}
