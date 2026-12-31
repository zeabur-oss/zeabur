use k8s_openapi::api::core::v1::EnvVar;
use serde_json::json;
use zeabur_model::WorkloadRef;

use super::{ErrorKind, PlanError, Planner, error, to_json};
use crate::json::{add, read_at, remove, replace, test};
use crate::rules::{EnvEdit, validate_env};

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl Planner<'_> {
    pub(crate) fn env(
        &mut self,
        reference: &WorkloadRef,
        container: Option<&str>,
        edits: &[EnvEdit],
    ) -> Result<(), PlanError> {
        validate_env(edits)
            .map_err(|r| error(ErrorKind::BadRequest, &r.0, "The variables are not valid."))?;
        let found = self.editable_workload(reference)?;
        let target = self.container(found, reference, container)?;
        let (index, container_pointer) = self.container_slot(found, &target)?;
        let name = target.name;
        self.patch(
            index,
            vec![test(&format!("{container_pointer}/name"), json!(name))],
        )?;
        for edit in edits {
            let current_env = match self.objects.get(index) {
                Some(w) => read_at::<Vec<EnvVar>>(&w.current, &format!("{container_pointer}/env"))?,
                None => None,
            };
            let entries = format!("{container_pointer}/env");
            let existing = current_env
                .as_ref()
                .and_then(|env| env.iter().position(|e| e.name == *edit.name()))
                .map(|at| format!("{entries}/{at}"));
            let named = |entry: &str| test(&format!("{entry}/name"), json!(edit.name()));
            let operations = match (edit, existing) {
                (EnvEdit::Set(set), existing) => {
                    let variable = to_json(set)?;
                    match existing {
                        Some(entry) => vec![named(&entry), replace(&entry, variable)],
                        None if current_env.is_some() => {
                            vec![add(&format!("{entries}/-"), variable)]
                        }
                        None => vec![add(&entries, json!([variable]))],
                    }
                }
                (EnvEdit::Remove { .. }, Some(entry)) => vec![named(&entry), remove(&entry)],
                (EnvEdit::Remove { name: variable }, None) => {
                    return Err(error(
                        ErrorKind::NotFound,
                        "unknown_env_var",
                        format!("Container {name} has no variable {variable}."),
                    ));
                }
            };
            self.patch(index, operations)?;
        }
        Ok(())
    }
}
