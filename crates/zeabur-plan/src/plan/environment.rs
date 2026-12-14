use k8s_openapi::api::core::v1::EnvVar;
use serde_json::json;
use zeabur_model::WorkloadRef;

use super::{ErrorKind, PlanError, Planner, container_at, error, workload_json, workload_target};
use crate::json::{add, pointer, read_at, remove, replace, test};
use crate::rules::{EnvEdit, env_entry, validate_env};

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
        let found = self.workload(reference)?;
        Self::refuse_managed(found.meta(), reference.kind.as_str(), &reference.name)?;
        let (name, position) = container_at(found, reference, container)?;
        let object = workload_json(found)?;
        let index = self.working(workload_target(found), object);
        self.impact.insert(reference.clone());
        let mut base: Vec<&str> = reference.kind.pod_template_path().to_vec();
        base.extend(["spec", "containers"]);
        let position_text = position.to_string();
        let mut container_path = base.clone();
        container_path.push(&position_text);
        let container_pointer = pointer(&container_path);
        for edit in edits {
            let current_env = match self.objects.get(index) {
                Some(w) => read_at::<Vec<EnvVar>>(&w.current, &format!("{container_pointer}/env"))?,
                None => None,
            };
            let existing = current_env
                .as_ref()
                .and_then(|env| env.iter().position(|e| e.name == edit.name));
            match (edit.op.as_str(), existing) {
                ("set", Some(at)) => {
                    let entry = format!("{container_pointer}/env/{at}");
                    self.patch(
                        index,
                        vec![
                            test(&format!("{entry}/name"), json!(edit.name)),
                            replace(&entry, env_entry(edit)),
                        ],
                    )?;
                }
                ("set", None) => {
                    let operation = if current_env.is_some() {
                        add(&format!("{container_pointer}/env/-"), env_entry(edit))
                    } else {
                        add(
                            &format!("{container_pointer}/env"),
                            json!([env_entry(edit)]),
                        )
                    };
                    self.patch(index, vec![operation])?;
                }
                (_, Some(at)) => {
                    let entry = format!("{container_pointer}/env/{at}");
                    self.patch(
                        index,
                        vec![
                            test(&format!("{entry}/name"), json!(edit.name)),
                            remove(&entry),
                        ],
                    )?;
                }
                (_, None) => {
                    return Err(error(
                        ErrorKind::NotFound,
                        "unknown_env_var",
                        format!("Container {name} has no variable {}.", edit.name),
                    ));
                }
            }
        }
        Ok(())
    }
}
