//! Each operational finding needs both evidence and a nearby counterexample.
#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests construct Kubernetes objects"
)]
#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use zeabur_gaps::{BUILTIN, ClusterTraits, Input};
    use zeabur_graph::{Snapshot, project};

    fn check(id: &str, objects: Vec<Value>, incomplete: bool) -> Vec<zeabur_model::Gap> {
        let mut snap = Snapshot {
            namespace: "shop".to_owned(),
            ..Snapshot::default()
        };
        for obj in objects {
            assert!(snap.insert(obj).expect("valid object"));
        }
        let p = project(&snap);
        let traits = ClusterTraits {
            workloads_incomplete: incomplete,
            ..ClusterTraits::default()
        };
        let rule = BUILTIN
            .iter()
            .find(|r| r.id().as_str() == id)
            .expect("registered rule");
        rule.check(&Input {
            project: &p,
            snapshot: &snap,
            services_readable: !incomplete,
            cluster: &traits,
            http_routes: &[],
        })
    }
    fn pair(id: &str, hit: Vec<Value>, clear: Vec<Value>) {
        let result = check(id, hit, false);
        assert_eq!(result.len(), 1, "{id}: {result:?}");
        assert_eq!(result.first().expect("one finding").rule.as_str(), id);
        assert_eq!(
            check(id, clear, false),
            Vec::<zeabur_model::Gap>::new(),
            "{id}"
        );
    }
    fn object(kind: &str, spec: &Value) -> Value {
        let version = match kind {
            "Deployment" | "StatefulSet" => "apps/v1",

            "HorizontalPodAutoscaler" => "autoscaling/v2",

            "Ingress" => "networking.k8s.io/v1",
            _ => "v1",
        };
        json!({"apiVersion":version,"kind":kind,"metadata":{"name":"api","namespace":"shop","generation":1},"spec":spec})
    }
    fn deployment(c: &Value) -> Value {
        object(
            "Deployment",
            &json!({"replicas":1,"selector":{"matchLabels":{"app":"api"}},"template":{"metadata":{"labels":{"app":"api"}},"spec":{"containers":[c]}}}),
        )
    }
    fn app() -> Value {
        deployment(&json!({"name":"app","image":"api"}))
    }
    fn hpa() -> Value {
        object(
            "HorizontalPodAutoscaler",
            &json!({"scaleTargetRef":{"apiVersion":"apps/v1","kind":"Deployment","name":"api"},"maxReplicas":5,"metrics":[{"type":"Resource","resource":{"name":"cpu","target":{"type":"Utilization","averageUtilization":60}}}]}),
        )
    }
    #[test]
    fn an_autoscaler_that_cannot_read_its_metric() {
        let mut h = hpa();
        h["status"] = json!({"desiredReplicas":5,"currentReplicas":5,"conditions":[{"type":"ScalingActive","status":"False","reason":"FailedGetResourceMetric"}]});
        let mut clear = h.clone();
        clear["status"]["conditions"] = json!([]);
        pair("hpa-metric", vec![h], vec![clear]);
    }
    fn svc() -> Value {
        object(
            "Service",
            &json!({"selector":{"app":"api"},"ports":[{"name":"web","port":80,"targetPort":8080}]}),
        )
    }
    #[test]
    fn selector_survives_scale_to_zero() {
        let mut zero = app();
        zero["spec"]["replicas"] = json!(0);
        pair("service-selector", vec![svc()], vec![svc(), zero]);
        assert_eq!(check("service-selector", vec![svc()], true), []);
        let mut external = svc();
        external["spec"]["selector"] = Value::Null;
        assert_eq!(check("service-selector", vec![external], false), []);
    }
    /// `CloudNativePG` keeps `db-ro` for replicas that a database with one instance does not have.
    #[test]
    fn a_service_of_an_operator_can_match_nothing() {
        let mut read_only = svc();
        read_only["metadata"]["name"] = json!("db-ro");
        let by_hand = read_only.clone();
        read_only["metadata"]["ownerReferences"] = json!([{"apiVersion":"postgresql.cnpg.io/v1",
            "kind":"Cluster","name":"db","uid":"1","controller":true}]);
        pair("service-selector", vec![by_hand], vec![read_only]);
    }
    /// The diagnosis of the workload tells about its Service, and about the one its replicas use.
    #[test]
    fn a_service_of_a_workload_is_left_to_its_diagnosis() {
        let mut other = app();
        other["spec"]["template"]["metadata"]["labels"] = json!({"app":"other"});
        assert_eq!(
            check("service-selector", vec![svc(), other.clone()], false),
            []
        );
        other["kind"] = json!("StatefulSet");
        other["metadata"]["name"] = json!("db");
        other["spec"]["serviceName"] = json!("api");
        let alone = other.clone();
        other["spec"]["replicas"] = json!(3);
        pair("service-selector", vec![svc(), alone], vec![svc(), other]);
    }
    #[test]
    fn an_ingress_uses_a_port_that_its_service_has() {
        let ingress = |port: Value| {
            object(
                "Ingress",
                &json!({"rules":[{"http":{"paths":[{"path":"/","pathType":"Prefix","backend":{"service":{"name":"api","port":port}}}]}}]}),
            )
        };
        for (wrong, right) in [
            (json!({"number":8080}), json!({"number":80})),
            (json!({"name":"http"}), json!({"name":"web"})),
        ] {
            pair(
                "dangling-route",
                vec![svc(), ingress(wrong)],
                vec![svc(), ingress(right)],
            );
        }
        let mut external = svc();
        external["spec"] = json!({"type":"ExternalName","externalName":"api.example.test"});
        let gaps = check(
            "dangling-route",
            vec![external, ingress(json!({"number":443}))],
            false,
        );
        assert_eq!(gaps, []);
    }
    #[test]
    fn claim_lifecycle() {
        let mut claim = object(
            "PersistentVolumeClaim",
            &json!({"storageClassName":"late","accessModes":["ReadWriteOnce"]}),
        );
        claim["status"] = json!({"phase":"Pending"});
        let mut lost = claim.clone();
        lost["status"]["phase"] = json!("Lost");
        pair("claim-lost", vec![lost], vec![claim]);
    }
    #[test]
    fn paused() {
        let mut d = app();
        d["spec"]["paused"] = json!(true);
        d["status"] = json!({"replicas":1,"observedGeneration":1,"updatedReplicas":0});
        let risk = d.clone();
        d["status"]["updatedReplicas"] = json!(1);
        pair("paused-rollout", vec![risk], vec![d]);
    }
}
