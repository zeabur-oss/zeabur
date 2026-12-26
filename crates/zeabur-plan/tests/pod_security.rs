//! Pod Security: a service's profile writes or removes the restricted settings on its pod
//! template, and is refused when the template would still break the level.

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

    fn strict_with(own: &Value, pod: &Value) -> Value {
        let mut context =
            json!({"allowPrivilegeEscalation": false, "capabilities": {"drop": ["ALL"]}});
        context
            .as_object_mut()
            .unwrap()
            .extend(own.as_object().unwrap().clone());
        let mut spec = json!({
            "securityContext": {"runAsNonRoot": true, "seccompProfile": {"type": "RuntimeDefault"}},
            "containers": [{"name": "web", "image": "nginx", "securityContext": context}]
        });
        spec.as_object_mut()
            .unwrap()
            .extend(pod.as_object().unwrap().clone());
        deployment("web", &spec)
    }

    #[test]
    fn restricted_removes_added_capabilities_from_every_container_and_says_so() {
        let adds = |names: &[&str]| json!({"capabilities": {"add": names}});
        let stored = deployment(
            "web",
            &json!({
                "initContainers": [{"name": "own-data", "image": "busybox",
                                    "securityContext": adds(&["CHOWN", "FOWNER"])}],
                "containers": [
                    {"name": "web", "image": "nginx",
                     "securityContext": adds(&["NET_BIND_SERVICE", "CHOWN"])},
                    {"name": "log", "image": "busybox"}
                ]
            }),
        );
        let plan = planned(std::slice::from_ref(&stored), vec![profile(Restricted)]).unwrap();
        let strict = written(&plan, &stored, "Deployment");
        let pod = &strict["spec"]["template"]["spec"];
        assert_eq!(
            pod["initContainers"][0]["securityContext"]["capabilities"],
            json!({"drop": ["ALL"]})
        );
        assert_eq!(
            pod["containers"][0]["securityContext"]["capabilities"],
            json!({"add": ["NET_BIND_SERVICE"], "drop": ["ALL"]})
        );
        assert_eq!(
            serde_json::to_value(&plan.warnings).unwrap(),
            json!([{"type": "removesCapabilities",
            "workload": {"kind": "Deployment", "name": "web"},
            "containers": [
                {"container": "own-data", "capabilities": ["CHOWN", "FOWNER"]},
                {"container": "web", "capabilities": ["CHOWN"]}
            ]}])
        );

        let plan = planned(std::slice::from_ref(&strict), vec![profile(Baseline)]).unwrap();
        let compatible = written(&plan, &strict, "Deployment");
        assert_eq!(
            compatible["spec"]["template"]["spec"]["containers"][0]["securityContext"]["capabilities"],
            json!({"add": ["NET_BIND_SERVICE"]})
        );
        assert_eq!(plan.warnings, vec![]);
    }

    #[test]
    fn a_service_that_is_strict_but_for_a_capability_is_not_unchanged() {
        let stored = strict_with(
            &json!({"capabilities": {"add": ["CHOWN"], "drop": ["ALL"]}}),
            &json!({}),
        );
        let plan = planned(std::slice::from_ref(&stored), vec![profile(Restricted)]).unwrap();
        assert_eq!(plan.warnings.len(), 1, "{:?}", plan.warnings);
    }

    #[test]
    fn a_level_that_the_yaml_still_breaks_is_refused_and_the_setting_named() {
        let host_path = json!({"volumes": [{"name": "logs", "hostPath": {"path": "/var/log"}}]});
        let cases = [
            (
                Restricted,
                json!({"runAsUser": 0}),
                json!({}),
                " has runAsUser: 0 in ",
            ),
            (
                Restricted,
                json!({"procMount": "Unmasked"}),
                json!({}),
                " has procMount: Unmasked in ",
            ),
            (
                Restricted,
                json!({}),
                json!({"hostNetwork": true}),
                "hostNetwork: true",
            ),
            (Baseline, json!({}), host_path, "volumes.hostPath: logs"),
            // With more than one container the refusal says which.
            (
                Restricted,
                json!({"runAsUser": 0}),
                json!({"initContainers": [{"name": "migrate", "image": "nginx"}]}),
                " has runAsUser: 0 (web) in ",
            ),
            (
                Baseline,
                json!({"seccompProfile": {"type": "Unconfined"}}),
                json!({}),
                " has seccompProfile.type: Unconfined in ",
            ),
        ];
        for (level, own, pod, named) in cases {
            let refused = planned(&[strict_with(&own, &pod)], vec![profile(level)]).unwrap_err();
            assert_eq!(refused.code, "breaks_level", "{refused:?}");
            assert!(
                refused.detail.contains(named),
                "{named}: {}",
                refused.detail
            );
        }
        // The setting that Compatible allows does not stop it.
        planned(
            &[strict_with(&json!({"runAsUser": 0}), &json!({}))],
            vec![profile(Baseline)],
        )
        .unwrap();
        let privileged = planned(&[nginx()], vec![profile(Privileged)]).unwrap_err();
        assert_eq!(privileged.code, "unknown_profile");
    }
}
