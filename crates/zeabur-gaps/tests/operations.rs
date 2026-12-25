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
            delayed_classes: ["late".to_owned()].into(),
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
            "PodDisruptionBudget" => "policy/v1",
            "HorizontalPodAutoscaler" => "autoscaling/v2",
            "CronJob" => "batch/v1",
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
    fn autoscaler_requests() {
        let mut ok = app();
        ok["spec"]["template"]["spec"]["containers"][0]["resources"] =
            json!({"requests":{"cpu":"50m"}});
        let mut with_proxy = ok.clone();
        with_proxy["spec"]["template"]["spec"]["initContainers"] =
            json!([{"name":"proxy","restartPolicy":"Always"}]);
        let items = check("hpa-requests", vec![with_proxy.clone(), hpa()], false);
        assert_eq!(items[0].message.params["missing"], "proxy: requests.cpu");
        pair("hpa-requests", vec![with_proxy, hpa()], vec![ok, hpa()]);
        let mut absolute = hpa();
        absolute["spec"]["metrics"][0]["resource"]["target"] =
            json!({"type":"AverageValue","averageValue":"2"});
        assert_eq!(check("hpa-requests", vec![app(), absolute], false), []);
    }
    #[test]
    fn controller_conditions() {
        for (id, kind, status, reason) in [
            (
                "hpa-metric",
                "ScalingActive",
                "False",
                "FailedGetResourceMetric",
            ),
            ("hpa-capped", "ScalingLimited", "True", "TooManyReplicas"),
        ] {
            let mut h = hpa();
            h["status"] = json!({"desiredReplicas":5,"currentReplicas":5,"conditions":[{"type":kind,"status":status,"reason":reason}]});
            let mut clear = h.clone();
            clear["status"]["conditions"] = json!([]);
            pair(id, vec![h], vec![clear]);
        }
    }
    #[test]
    fn conflicting_scale_targets() {
        let mut second = hpa();
        second["metadata"]["name"] = json!("second");
        let mut other = second.clone();
        other["spec"]["scaleTargetRef"]["kind"] = json!("StatefulSet");
        pair("hpa-conflict", vec![hpa(), second], vec![hpa(), other]);
    }
    fn pdb() -> Value {
        object(
            "PodDisruptionBudget",
            &json!({"minAvailable":1,"selector":{"matchLabels":{"app":"api"}}}),
        )
    }
    #[test]
    fn disruption_headroom() {
        let mut b = pdb();
        b["status"] = json!({"observedGeneration":1,"currentHealthy":1,"desiredHealthy":1,"expectedPods":1,"disruptionsAllowed":0});
        let mut old = b.clone();
        old["metadata"]["generation"] = json!(2);
        pair("pdb-headroom", vec![b], vec![old]);
    }
    #[test]
    fn overlapping_budgets() {
        let mut pod = object("Pod", &json!({"containers":[{"name":"api"}]}));
        pod["metadata"]["labels"] = json!({"app":"api"});
        pod["status"] = json!({"phase":"Running"});
        let mut other = pdb();
        other["metadata"]["name"] = json!("other");
        other["spec"]["selector"] = json!({"matchExpressions":[{"key":"app","operator":"Exists"}]});
        let mut clear = other.clone();
        clear["spec"]["selector"] = Value::Null;
        pair(
            "pdb-overlap",
            vec![pod.clone(), pdb(), other],
            vec![pod, pdb(), clear],
        );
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
    #[test]
    fn ingress_uses_the_service_port() {
        let ing = object(
            "Ingress",
            &json!({"defaultBackend":{"service":{"name":"api","port":{"name":"web"}}}}),
        );
        let mut bad = ing.clone();
        bad["spec"]["defaultBackend"]["service"]["port"] = json!({"number":8080});
        assert_eq!(check("ingress-service", vec![ing.clone()], true), []);
        pair(
            "ingress-service",
            vec![ing.clone()],
            vec![ing.clone(), svc()],
        );
        pair("ingress-port", vec![bad, svc()], vec![ing, svc()]);
    }
    #[test]
    fn governing_service() {
        let mut sts = app();
        sts["kind"] = json!("StatefulSet");
        sts["spec"]["serviceName"] = json!("api");
        sts["spec"]["replicas"] = json!(3);
        let mut alone = sts.clone();
        alone["spec"]["replicas"] = json!(1);
        pair("stateful-service", vec![sts.clone()], vec![sts, svc()]);
        assert_eq!(check("stateful-service", vec![alone], true), []);
    }
    #[test]
    fn config_delivery() {
        let mut file = deployment(
            &json!({"name":"app","volumeMounts":[{"name":"cfg","mountPath":"/etc/config","subPath":"file"}]}),
        );
        file["spec"]["template"]["spec"]["volumes"] =
            json!([{"name":"cfg","configMap":{"name":"cfg"}}]);
        let mut dir = file.clone();
        dir["spec"]["template"]["spec"]["containers"][0]["volumeMounts"][0]["subPath"] =
            Value::Null;
        pair("config-subpath", vec![file], vec![dir]);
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
        pair("claim-lost", vec![lost], vec![claim.clone()]);
        let mut d = app();
        d["spec"]["template"]["spec"]["volumes"] =
            json!([{"name":"disk","persistentVolumeClaim":{"claimName":"api"}}]);
        let mut pinned = d.clone();
        pinned["spec"]["template"]["spec"]["nodeName"] = json!("worker");
        pair(
            "binding-node",
            vec![claim.clone(), pinned],
            vec![claim.clone(), d.clone()],
        );
        let mut stop = d.clone();
        stop["spec"]["strategy"] = json!({"type":"Recreate"});
        pair("rollout-volume", vec![d, claim.clone()], vec![stop, claim]);
    }
    #[test]
    fn each_claim_is_reported_once_per_workload() {
        let mut d = app();
        d["spec"]["template"]["spec"]["nodeName"] = json!("worker");
        d["spec"]["template"]["spec"]["volumes"] = json!([
            {"name":"data","persistentVolumeClaim":{"claimName":"data"}},
            {"name":"other","persistentVolumeClaim":{"claimName":"data"}},
            {"name":"logs","persistentVolumeClaim":{"claimName":"logs"}}
        ]);
        let mut objects = vec![d];
        for name in ["data", "logs"] {
            let mut claim = object(
                "PersistentVolumeClaim",
                &json!({"storageClassName":"late","accessModes":["ReadWriteOnce"]}),
            );
            claim["metadata"]["name"] = json!(name);
            claim["status"] = json!({"phase":"Pending"});
            objects.push(claim);
        }
        for rule in ["binding-node", "rollout-volume"] {
            let gaps = check(rule, objects.clone(), false);
            let names: Vec<_> = gaps
                .iter()
                .filter_map(|gap| gap.message.params.get("claim").map(String::as_str))
                .collect();
            assert_eq!(names, ["data", "logs"]);
        }
    }
    #[test]
    fn deadline() {
        let mut cron = object(
            "CronJob",
            &json!({"schedule":"* * * * *","startingDeadlineSeconds":5,"jobTemplate":{"spec":{"template":app()["spec"]["template"]}}}),
        );
        let risk = cron.clone();
        cron["spec"]["startingDeadlineSeconds"] = json!(10);
        pair("cron-deadline", vec![risk], vec![cron]);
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
    #[test]
    fn probe_port_is_container_local() {
        let mut d = deployment(
            &json!({"name":"app","readinessProbe":{"httpGet":{"path":"/","port":"web"}}}),
        );
        d["spec"]["template"]["spec"]["initContainers"] = json!([{"name":"proxy","restartPolicy":"Always","ports":[{"name":"web","containerPort":9090}]}]);
        let risk = d.clone();
        d["spec"]["template"]["spec"]["containers"][0]["readinessProbe"]["httpGet"]["port"] =
            json!(8080);
        pair("probe-port", vec![risk], vec![d]);
    }
}
