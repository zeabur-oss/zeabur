//! A Deployment's status and diagnoses during a change of image.
#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests construct Kubernetes objects"
)]

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_graph::{Snapshot, project};
    use zeabur_model::{DiagnosisKind, Health, Service, StatusWord};

    fn rollout(failing: &str) -> Snapshot {
        let mut snapshot = Snapshot::default();
        snapshot.insert(json!({
            "apiVersion":"apps/v1","kind":"Deployment",
            "metadata":{"name":"web","uid":"web","generation":2,
                "annotations":{"deployment.kubernetes.io/revision":"2"}},
            "spec":{"selector":{},"template":{"spec":{"containers":[{"name":"app","image":"web:2"}]}}},
            "status":{"replicas":2,"updatedReplicas":1,"observedGeneration":2,
                "readyReplicas":i32::from(failing == "new"),
                "conditions":[{"type":"Progressing","status":"True","reason":"ReplicaSetUpdated"}]}
        })).unwrap();
        for (name, revision) in [("old", "1"), ("new", "2")] {
            snapshot.insert(json!({
                "apiVersion":"apps/v1","kind":"ReplicaSet",
                "metadata":{"name":name,"uid":name,"annotations":{"deployment.kubernetes.io/revision":revision},
                    "ownerReferences":[{"apiVersion":"apps/v1","kind":"Deployment","name":"web","uid":"web","controller":true}]}
            })).unwrap();
            let ready = name == "old" && failing != name;
            let state = if ready {
                json!({"running":{}})
            } else {
                json!({"waiting":{"reason":if failing == name {"ImagePullBackOff"} else {"ContainerCreating"}}})
            };
            snapshot.insert(json!({
                "apiVersion":"v1","kind":"Pod",
                "metadata":{"name":name,"ownerReferences":[{"apiVersion":"apps/v1","kind":"ReplicaSet","name":name,"uid":name,"controller":true}]},
                "spec":{"containers":[{"name":"app","image":format!("web:{revision}")}]},
                "status":{"phase":if ready {"Running"} else {"Pending"},
                    "conditions":[{"type":"Ready","status":if ready {"True"} else {"False"}}],
                    "containerStatuses":[{"name":"app","image":format!("web:{revision}"),"imageID":"","restartCount":0,"ready":ready,"state":state}]}
            })).unwrap();
        }
        snapshot
    }

    fn read(snapshot: &Snapshot) -> Service {
        let mut service = project(snapshot).services.pop().unwrap();
        service.diagnoses = zeabur_gaps::diagnose(&service, snapshot, &[], &[]);
        service
    }

    fn image_pull(service: &Service, name: &str) -> bool {
        service
            .diagnoses
            .iter()
            .any(|d| d.kind == DiagnosisKind::ImagePull && d.pods.iter().any(|pod| pod == name))
    }

    #[test]
    fn the_replaced_pod_is_visible_but_does_not_fail_the_rollout() {
        let service = read(&rollout("old"));
        assert!(service.pods.iter().any(|pod| pod.name == "old"));
        assert_eq!(service.status.health, Health::Progress);
        assert_eq!(service.status.word, StatusWord::RollingOut);
        assert!(
            !service
                .diagnoses
                .iter()
                .any(|d| d.kind == DiagnosisKind::ImagePull)
        );
    }

    #[test]
    fn a_ready_old_pod_does_not_hide_a_stuck_rollout() {
        let service = read(&rollout("new"));
        assert_eq!(service.status.word, StatusWord::RolloutStuck);
        assert!(image_pull(&service, "new"));
    }

    #[test]
    fn only_the_current_pod_can_report_a_scheduling_failure() {
        let mut snapshot = rollout("old");
        for pod in &mut snapshot.pods {
            pod.status.as_mut().unwrap().conditions = Some(vec![
                serde_json::from_value(json!({
                    "type":"PodScheduled","status":"False","reason":"Unschedulable",
                    "message":"0/1 nodes are available: 1 Insufficient cpu."
                }))
                .unwrap(),
            ]);
        }
        let service = read(&snapshot);
        let scheduled = service
            .diagnoses
            .iter()
            .find(|d| d.kind == DiagnosisKind::Unschedulable)
            .unwrap();
        assert_eq!(scheduled.pods, ["new"]);
    }

    #[test]
    fn either_missing_revision_keeps_the_failure() {
        for missing_deployment in [true, false] {
            let mut snapshot = rollout("old");
            if missing_deployment {
                snapshot.deployments[0].metadata.annotations = None;
            } else {
                snapshot.replica_sets[0].annotations = None;
            }
            let service = read(&snapshot);
            assert_eq!(service.status.word, StatusWord::Failing);
            assert!(image_pull(&service, "old"));
        }
    }

    #[test]
    fn a_paused_template_edit_keeps_the_current_pod_failure() {
        let mut snapshot = rollout("old");
        snapshot
            .replica_sets
            .retain(|rs| rs.name.as_deref() == Some("old"));
        snapshot
            .pods
            .retain(|pod| pod.metadata.name.as_deref() == Some("old"));
        let deployment = &mut snapshot.deployments[0];
        deployment
            .metadata
            .annotations
            .clone_from(&snapshot.replica_sets[0].annotations);
        deployment.spec.as_mut().unwrap().paused = Some(true);
        let service = read(&snapshot);
        assert_eq!(service.status.word, StatusWord::Failing);
        assert!(image_pull(&service, "old"));
    }
}
