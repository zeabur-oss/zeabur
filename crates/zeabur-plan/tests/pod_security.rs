//! Pod Security: a service's profile writes or removes the restricted settings on its pod
//! template. Whether the template then meets the level is kube-apiserver's answer to the dry run
//! (`tests/kubernetes`), not checked here.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod tests {
    use serde_json::{Value, from_value, json};
    use zeabur_graph::Snapshot;
    use zeabur_model::PodSecurityLevel::{Baseline, Privileged, Restricted};
    use zeabur_model::{PodSecurityLevel, WorkloadKind, WorkloadRef};
    use zeabur_plan::json::apply_patch;
    use zeabur_plan::{Change, Input, Plan, PlanError, PlanRequest, Write, plan};

    fn deployment(name: &str, spec: &Value) -> Value {
        json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": name, "namespace": "shop", "resourceVersion": "3", "generation": 1},
            "spec": {"selector": {"matchLabels": {"app": name}}, "template": {
                "metadata": {"labels": {"app": name}}, "spec": spec}}
        })
    }

    fn nginx() -> Value {
        deployment(
            "web",
            &json!({"containers": [{"name": "web", "image": "nginx"}]}),
        )
    }

    fn web() -> WorkloadRef {
        WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "web".to_owned(),
        }
    }

    fn profile(profile: PodSecurityLevel) -> Change {
        Change::SecurityProfile {
            workload: web(),
            profile,
        }
    }

    fn planned(workloads: &[Value], changes: Vec<Change>) -> Result<Plan, PlanError> {
        let snapshot = Snapshot {
            namespace: "shop".to_owned(),
            deployments: workloads
                .iter()
                .map(|w| from_value(w.clone()).unwrap())
                .collect(),
            ..Snapshot::default()
        };
        plan(
            Input::new(&snapshot, "2026-10-23T00:00:00Z"),
            &PlanRequest { changes },
        )
    }

    fn written(plan: &Plan, stored: &Value, kind: &str) -> Value {
        let object = plan.objects.iter().find(|o| o.target.kind == kind).unwrap();
        let Write::Patch { operations, .. } = &object.write else {
            panic!("{kind} is patched");
        };
        let after = apply_patch(stored, operations).unwrap();
        assert_eq!(Some(zeabur_graph::manifest::clean(&after)), object.after);
        after
    }

    #[test]
    fn restricted_writes_the_levels_settings_and_baseline_lets_root_run_again() {
        let stored = nginx();
        let plan = planned(std::slice::from_ref(&stored), vec![profile(Restricted)]).unwrap();
        let strict = written(&plan, &stored, "Deployment");
        assert_eq!(
            strict["spec"]["template"]["spec"]["securityContext"],
            json!({"runAsNonRoot": true, "seccompProfile": {"type": "RuntimeDefault"}})
        );
        assert_eq!(plan.impact, vec![web()]);
        let container = &strict["spec"]["template"]["spec"]["containers"][0];
        assert_eq!(
            container["securityContext"],
            json!({"allowPrivilegeEscalation": false, "capabilities": {"drop": ["ALL"]}})
        );
        let again = planned(std::slice::from_ref(&strict), vec![profile(Restricted)]).unwrap_err();
        assert_eq!(again.code, "unchanged");

        let plan = planned(std::slice::from_ref(&strict), vec![profile(Baseline)]).unwrap();
        let compatible = written(&plan, &strict, "Deployment");
        let pod = &compatible["spec"]["template"]["spec"];
        assert_eq!(
            pod["securityContext"],
            json!({"seccompProfile": {"type": "RuntimeDefault"}})
        );
        assert_eq!(
            pod["containers"][0]["securityContext"],
            json!({"allowPrivilegeEscalation": false})
        );
    }

    #[test]
    fn restricted_keeps_what_only_an_edit_changes() {
        let root = deployment(
            "web",
            &json!({"containers": [{"name": "web", "image": "nginx", "securityContext": {"runAsUser": 0}}]}),
        );
        let plan = planned(std::slice::from_ref(&root), vec![profile(Restricted)]).unwrap();
        let strict = written(&plan, &root, "Deployment");
        assert_eq!(
            strict["spec"]["template"]["spec"]["containers"][0]["securityContext"]["runAsUser"],
            0
        );
        let privileged = planned(&[nginx()], vec![profile(Privileged)]).unwrap_err();
        assert_eq!(privileged.code, "unknown_profile");
    }
}
