//! What a plan writes to an object that exists, as a property over every change kind that does so
//! [quickcheck]: the write is the change the person approves. The JSON Patch [rfc6902], applied to the
//! object as it is stored, gives exactly the object the plan shows as the result. No other RFC
//! 6902 implementation is in the dependency tree, so the patch is applied with Zeabur's; what the
//! property adds is that the whole write (its precondition, and the operations of several changes
//! to one object in order) holds on the stored object, not on the planner's working copy.
//! kube-apiserver's own answer is checked by the cluster tests. A key edit of a Secret writes
//! `stringData`, which kube-apiserver folds into `data`; its result comes from the server's dry
//! run, so here the patch only has to hold on the stored object. The Secret's values are readable
//! here for its YAML edit: a plan without them cannot show the keys it does not touch.
//!
//! The cases are generated: the workload's kind, its container, variables, port and mount, the
//! routes' hostnames and the keys of a ConfigMap and a Secret.
//!
//! [quickcheck]: https://www.cs.tufts.edu/comp/150FP/archive/john-hughes/quick.pdf
//! [rfc6902]: https://www.rfc-editor.org/rfc/rfc6902

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use base64::Engine as _;
    use proptest::prelude::*;
    use serde_json::{Value, from_value, json};
    use zeabur_graph::Snapshot;
    use zeabur_model::{PodSecurityLevel, WorkloadKind, WorkloadRef};
    use zeabur_plan::checks::{ProbeHandler, ProbeRequest, ResourceRef};
    use zeabur_plan::json::apply_patch;
    use zeabur_plan::rules::EnvEdit;
    use zeabur_plan::{
        Change, ClusterInputs, DataEdit, DataKind, Fetched, Input, Plan, PlanError, PlanRequest,
        ProbeKind, Reads, Release, ReleasePods, RouteKind, RouteRef, Write, plan,
    };

    const NOW: &str = "2026-10-15T00:00:00Z";

    /// One generated project: a workload `app` with one container, its Service, a route with
    /// several hostnames, a ConfigMap `settings`, a Secret `credentials` and a claim `data`.
    #[derive(Debug, Clone)]
    struct World {
        kind: WorkloadKind,
        container: String,
        /// At least one variable.
        env: BTreeMap<String, String>,
        port: i32,
        mount: String,
        /// At least two, so one can be removed.
        hosts: BTreeSet<String>,
        /// The route is an Ingress, else an `HTTPRoute`.
        ingress: bool,
        /// The key the ConfigMap and the Secret hold.
        key: String,
        team: String,
    }

    fn world() -> impl Strategy<Value = World> {
        (
            prop::sample::select(vec![
                WorkloadKind::Deployment,
                WorkloadKind::StatefulSet,
                WorkloadKind::DaemonSet,
                WorkloadKind::CronJob,
            ]),
            "[a-z][a-z0-9-]{0,7}",
            prop::collection::btree_map("[A-Z][A-Z_]{0,5}", "[0-9][a-z0-9]{0,5}", 1..4),
            1_i32..65536,
            "/[a-z]{1,6}(/[a-z]{1,6})?",
            prop::collection::btree_set("[a-z]{1,8}", 2..4),
            any::<bool>(),
            "[a-z][a-z0-9._-]{0,8}",
            "[a-z]{1,6}",
        )
            .prop_map(
                |(kind, container, env, port, mount, hosts, ingress, key, team)| World {
                    kind,
                    container,
                    env,
                    port,
                    mount,
                    hosts: hosts
                        .into_iter()
                        .map(|h| format!("{h}.example.test"))
                        .collect(),
                    ingress,
                    key,
                    team,
                },
            )
    }

    impl World {
        fn reference(&self) -> WorkloadRef {
            WorkloadRef {
                kind: self.kind,
                name: "app".to_owned(),
            }
        }

        fn first_variable(&self) -> String {
            self.env.keys().next().cloned().unwrap_or_default()
        }

        fn first_host(&self) -> String {
            self.hosts.iter().next().cloned().unwrap_or_default()
        }

        fn template(&self, image: &str) -> Value {
            let env: Vec<Value> = self
                .env
                .iter()
                .map(|(name, value)| json!({"name": name, "value": value}))
                .collect();
            json!({
                "metadata": {"labels": {"app": "app"}},
                "spec": {
                    "containers": [{
                        "name": self.container, "image": image, "env": env,
                        "ports": [{"name": "web", "containerPort": self.port, "protocol": "TCP"}],
                        "volumeMounts": [{"name": "data", "mountPath": self.mount}],
                        "livenessProbe": {"tcpSocket": {"port": self.port}},
                        "resources": {"requests": {"cpu": "100m"}}
                    }],
                    "volumes": [{"name": "data", "emptyDir": {}}]
                }
            })
        }

        /// The workload as kube-apiserver stores it.
        fn workload(&self) -> Value {
            let template = self.template("example/app:2");
            let selector = json!({"matchLabels": {"app": "app"}});
            let spec = match self.kind {
                WorkloadKind::CronJob => {
                    json!({"schedule": "0 * * * *", "jobTemplate": {"spec": {"template": template}}})
                }
                WorkloadKind::DaemonSet => json!({"selector": selector, "template": template}),
                WorkloadKind::StatefulSet => json!({"replicas": 1, "serviceName": "app",
                    "selector": selector, "template": template}),
                WorkloadKind::Job => json!({"template": template}),
                WorkloadKind::Deployment => {
                    json!({"replicas": 1, "selector": selector, "template": template})
                }
            };
            json!({
                "apiVersion": self.resource().api_version(), "kind": self.kind.as_str(),
                "metadata": {"name": "app", "namespace": "demo", "resourceVersion": "7",
                             "generation": 2, "labels": {"app": "app", "team": self.team}},
                "spec": spec
            })
        }

        fn resource(&self) -> ResourceRef {
            let (group, resource) = match self.kind {
                WorkloadKind::CronJob => ("batch", "cronjobs"),
                WorkloadKind::DaemonSet => ("apps", "daemonsets"),
                WorkloadKind::StatefulSet => ("apps", "statefulsets"),
                WorkloadKind::Job => ("batch", "jobs"),
                WorkloadKind::Deployment => ("apps", "deployments"),
            };
            ResourceRef {
                group: group.to_owned(),
                version: "v1".to_owned(),
                resource: resource.to_owned(),
            }
        }

        /// Every object of the project as stored, by the name the cases use.
        fn objects(&self) -> BTreeMap<&'static str, Value> {
            let mut objects = BTreeMap::from([
                ("workload", self.workload()),
                (
                    "service",
                    json!({"apiVersion": "v1", "kind": "Service",
                        "metadata": {"name": "app", "namespace": "demo", "resourceVersion": "3"},
                        "spec": {"selector": {"app": "app"},
                                 "ports": [{"name": "http", "port": 80, "targetPort": self.port}]}}),
                ),
                (
                    "configmap",
                    json!({"apiVersion": "v1", "kind": "ConfigMap",
                        "metadata": {"name": "settings", "namespace": "demo", "resourceVersion": "4"},
                        "data": {(self.key.clone()): "1"}}),
                ),
                (
                    "secret",
                    json!({"apiVersion": "v1", "kind": "Secret", "type": "Opaque",
                        "metadata": {"name": "credentials", "namespace": "demo", "resourceVersion": "5"},
                        "data": {(self.key.clone()): base64::engine::general_purpose::STANDARD.encode("s3cret")}}),
                ),
                (
                    "claim",
                    json!({"apiVersion": "v1", "kind": "PersistentVolumeClaim",
                        "metadata": {"name": "data", "namespace": "demo", "resourceVersion": "6"},
                        "spec": {"accessModes": ["ReadWriteOnce"],
                                 "resources": {"requests": {"storage": "1Gi"}}}}),
                ),
            ]);
            let route = if self.ingress {
                let rules: Vec<Value> = self
                    .hosts
                    .iter()
                    .map(|h| {
                        json!({"host": h, "http": {"paths": [{"path": "/", "pathType": "Prefix",
                            "backend": {"service": {"name": "app", "port": {"number": 80}}}}]}})
                    })
                    .collect();
                json!({"apiVersion": "networking.k8s.io/v1", "kind": "Ingress",
                    "metadata": {"name": "app-routes", "namespace": "demo", "resourceVersion": "8",
                                 "generation": 1},
                    "spec": {"rules": rules}})
            } else {
                json!({"apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
                    "metadata": {"name": "app-routes", "namespace": "demo", "resourceVersion": "8",
                                 "generation": 1},
                    "spec": {"hostnames": self.hosts,
                             "rules": [{"backendRefs": [{"name": "app", "port": 80}]}]}})
            };
            objects.insert("route", route);
            objects
        }

        fn route(&self) -> RouteRef {
            RouteRef {
                kind: if self.ingress {
                    RouteKind::Ingress
                } else {
                    RouteKind::HttpRoute
                },
                name: "app-routes".to_owned(),
            }
        }
    }

    /// The change kinds that write an object that exists.
    const CASES: usize = 19;

    /// Case `which` on `world`: the world (with the workload kind the change needs) and the change.
    #[expect(clippy::too_many_lines, reason = "one arm per change kind")]
    fn case(world: &World, which: usize) -> (World, Change) {
        let mut w = world.clone();
        // Only Deployments and StatefulSets scale, a CronJob keeps no releases, and a Service
        // selects the pods of a workload that runs them.
        match which {
            5 if !matches!(w.kind, WorkloadKind::Deployment | WorkloadKind::StatefulSet) => {
                w.kind = WorkloadKind::Deployment;
            }
            6 | 10 if w.kind == WorkloadKind::CronJob => w.kind = WorkloadKind::Deployment,
            _ => {}
        }
        let variable = w.first_variable();
        let host = w.first_host();
        let env_edit = |op: &str, value: Option<&str>| Change::Env {
            workload: w.reference(),
            container: Some(w.container.clone()),
            changes: vec![EnvEdit {
                op: op.to_owned(),
                name: variable.clone(),
                value: value.map(str::to_owned),
                value_from: None,
            }],
        };
        let yaml = |edit: &dyn Fn(&mut Value)| {
            let mut edited = zeabur_plan::edit::editable(&w.workload());
            edit(&mut edited);
            Change::Edit {
                resource: w.resource(),
                name: "app".to_owned(),
                yaml: edited.to_string(),
                base: None,
                spec_only: false,
            }
        };
        let containers = if w.kind == WorkloadKind::CronJob {
            "/spec/jobTemplate/spec/template/spec/containers/0"
        } else {
            "/spec/template/spec/containers/0"
        };
        match which {
            0 => (w.clone(), env_edit("set", Some("changed"))),
            1 => (w.clone(), env_edit("remove", None)),
            2 => (
                w.clone(),
                Change::Probe {
                    workload: w.reference(),
                    container: Some(w.container.clone()),
                    probe: ProbeKind::Liveness,
                    set: Some(ProbeRequest {
                        handler: ProbeHandler::HttpGet,
                        port: Some(w.port),
                        path: Some("/healthz".to_owned()),
                        scheme: None,
                        command: None,
                        initial_delay_seconds: None,
                        period_seconds: None,
                        timeout_seconds: None,
                        failure_threshold: None,
                    }),
                },
            ),
            3 => (
                w.clone(),
                Change::Resources {
                    workload: w.reference(),
                    container: Some(w.container.clone()),
                    requests: BTreeMap::from([("cpu".to_owned(), "250m".to_owned())]),
                    limits: BTreeMap::new(),
                },
            ),
            4 => (
                w.clone(),
                Change::EditMount {
                    workload: w.reference(),
                    container: Some(w.container.clone()),
                    mount_path: w.mount.clone(),
                    new_mount_path: None,
                    read_only: Some(true),
                },
            ),
            5 => (
                w.clone(),
                Change::Scale {
                    workload: w.reference(),
                    replicas: 3,
                },
            ),
            6 => (
                w.clone(),
                Change::Rollback {
                    workload: w.reference(),
                    revision: 1,
                },
            ),
            7 => (
                w.clone(),
                Change::Data {
                    kind: DataKind::ConfigMap,
                    name: "settings".to_owned(),
                    changes: vec![DataEdit {
                        op: "set".to_owned(),
                        key: w.key.clone(),
                        value: Some("2".to_owned()),
                    }],
                },
            ),
            8 => (
                w.clone(),
                Change::Data {
                    kind: DataKind::Secret,
                    name: "credentials".to_owned(),
                    changes: vec![DataEdit {
                        op: "remove".to_owned(),
                        key: w.key.clone(),
                        value: None,
                    }],
                },
            ),
            9 => (
                w.clone(),
                Change::ExpandVolume {
                    claim: "data".to_owned(),
                    size: "2Gi".to_owned(),
                },
            ),
            10 => (
                w.clone(),
                Change::AddDomain(zeabur_plan::AddDomainChange {
                    workload: w.reference(),
                    hostname: "new-domain.example.test".to_owned(),
                    certificate: None,
                    parent: None,
                }),
            ),
            11 => (
                w.clone(),
                Change::RenameDomain {
                    route: w.route(),
                    from: host,
                    to: "renamed-domain.example.test".to_owned(),
                },
            ),
            12 => (
                w.clone(),
                Change::RemoveDomain {
                    route: w.route(),
                    hostname: host,
                },
            ),
            13 => (
                w.clone(),
                yaml(&|o| {
                    if let Some(image) = o.pointer_mut(&format!("{containers}/image")) {
                        *image = json!("example/app:3");
                    }
                }),
            ),
            14 => (
                w.clone(),
                yaml(&|o| {
                    if let Some(port) = o.pointer_mut(&format!("{containers}/ports/0")) {
                        port["name"] = json!("http");
                    }
                }),
            ),
            15 => (
                w.clone(),
                yaml(&|o| o["metadata"]["labels"]["team"] = json!("platform")),
            ),
            // A Secret's YAML as the YAML view shows it, with its values.
            16 => {
                let mut edited = zeabur_plan::edit::editable(&w.objects()["secret"]);
                edited["type"] = json!("example.com/token");
                (
                    w.clone(),
                    Change::Edit {
                        resource: ResourceRef {
                            group: String::new(),
                            version: "v1".to_owned(),
                            resource: "secrets".to_owned(),
                        },
                        name: "credentials".to_owned(),
                        yaml: edited.to_string(),
                        base: None,
                        spec_only: false,
                    },
                )
            }
            17 => (
                w.clone(),
                Change::SecurityProfile {
                    workload: w.reference(),
                    profile: PodSecurityLevel::Restricted,
                },
            ),
            _ => {
                let mut edited = zeabur_plan::edit::editable(&w.objects()["configmap"]);
                edited["data"][&w.key] = json!("3");
                (
                    w.clone(),
                    Change::Edit {
                        resource: ResourceRef {
                            group: String::new(),
                            version: "v1".to_owned(),
                            resource: "configmaps".to_owned(),
                        },
                        name: "settings".to_owned(),
                        yaml: edited.to_string(),
                        base: None,
                        spec_only: false,
                    },
                )
            }
        }
    }

    /// What the API reads of `objects`: the snapshot, which has the Secret without its keys, the
    /// `HTTPRoute` objects and the values of the Secret.
    fn read(
        world: &World,
        objects: &BTreeMap<&'static str, Value>,
    ) -> (
        Snapshot,
        Vec<zeabur_model::http_route::HttpRoute>,
        BTreeMap<String, Vec<u8>>,
    ) {
        let object = |name: &str| objects.get(name).cloned().unwrap_or_default();
        let mut snapshot = Snapshot {
            namespace: "demo".to_owned(),
            ..Snapshot::default()
        };
        let workload = object("workload");
        match world.kind {
            WorkloadKind::CronJob => snapshot.cron_jobs.push(from_value(workload).unwrap()),
            WorkloadKind::DaemonSet => snapshot.daemon_sets.push(from_value(workload).unwrap()),
            WorkloadKind::StatefulSet => {
                snapshot.stateful_sets.push(from_value(workload).unwrap());
            }
            WorkloadKind::Job => snapshot.jobs.push(from_value(workload).unwrap()),
            WorkloadKind::Deployment => snapshot.deployments.push(from_value(workload).unwrap()),
        }
        snapshot
            .services
            .push(from_value(object("service")).unwrap());
        snapshot
            .config_maps
            .push(from_value(object("configmap")).unwrap());
        let mut secret = object("secret");
        let stored = secret
            .as_object_mut()
            .and_then(|s| s.remove("data"))
            .unwrap_or_default();
        snapshot.secrets.push(from_value(secret).unwrap());
        snapshot
            .persistent_volume_claims
            .push(from_value(object("claim")).unwrap());
        let mut routes = Vec::new();
        if world.ingress {
            snapshot
                .ingresses
                .push(from_value(object("route")).unwrap());
        } else {
            routes.push(from_value(object("route")).unwrap());
        }
        let values: BTreeMap<String, Vec<u8>> = stored
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(v.as_str().unwrap_or_default())
                    .unwrap();
                (k.clone(), bytes)
            })
            .collect();
        (snapshot, routes, values)
    }

    /// Plans `changes` against `objects`, as the API does with what it reads.
    fn planned(
        world: &World,
        objects: &BTreeMap<&'static str, Value>,
        changes: Vec<Change>,
    ) -> Result<Plan, PlanError> {
        let (snapshot, routes, values) = read(world, objects);
        let secret_values = BTreeMap::from([("credentials".to_owned(), values)]);
        let releases = BTreeMap::from([(
            world.reference(),
            vec![Release {
                revision: 1,
                name: "app-1".to_owned(),
                images: vec!["example/app:1".to_owned()],
                created_at: None,
                change_cause: None,
                changed: None,
                differences: Vec::new(),
                earlier_revisions: Vec::new(),
                current: false,
                pods: ReleasePods { ready: 0, total: 0 },
                template: world.template("example/app:1"),
                template_yaml: String::new(),
            }],
        )]);
        let fetched = [Fetched {
            resource: world.resource(),
            name: "app".to_owned(),
            object: objects.get("workload").cloned().unwrap_or_default(),
        }];
        plan(
            Input {
                http_routes: &routes,
                reads: Reads {
                    secret_values: &secret_values,
                    releases: &releases,
                    objects: &fetched,
                    ..Reads::default()
                },
                cluster: ClusterInputs {
                    storage_classes: None,
                    ..ClusterInputs::default()
                },
                ..Input::new(&snapshot, NOW)
            },
            &PlanRequest { changes },
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        /// Given changes to several objects (several to some), when the plan's patches are
        /// applied to the objects as stored, then each gives exactly the object the plan shows
        /// as the result: the `test` operations hold on the stored object, and nothing the plan
        /// does not show is written.
        #[test]
        fn each_patch_turns_the_stored_object_into_the_planned_one(
            world in world(),
            picks in prop::collection::btree_set(0..CASES, 1..5),
            restart in any::<bool>(),
        ) {
            let mut changes = Vec::new();
            let mut world = world;
            let mut picks = picks;
            // A renamed hostname is no longer there to remove.
            if picks.contains(&11) {
                picks.remove(&12);
            }
            // A Secret's key edit and its YAML edit are planned apart.
            if picks.contains(&16) {
                picks.remove(&8);
            }
            // Changes that need another workload kind are planned on that kind alone.
            for which in picks {
                let (adjusted, change) = case(&world, which);
                if adjusted.kind != world.kind {
                    if !changes.is_empty() {
                        continue;
                    }
                    world = adjusted;
                }
                changes.push(change);
            }
            if restart && world.kind != WorkloadKind::CronJob {
                changes.push(Change::Restart { workload: world.reference() });
            }
            let objects = world.objects();
            let plan = planned(&world, &objects, changes).map_err(|e| TestCaseError::fail(format!("{}: {}", e.code, e.detail)))?;
            for object in &plan.objects {
                let stored = objects
                    .values()
                    .find(|o| o["kind"] == object.target.kind.as_str() && o["metadata"]["name"] == object.target.name.as_str())
                    .unwrap();
                let Write::Patch { operations } = &object.write else {
                    return Err(TestCaseError::fail(format!("{} is not patched", object.target.name)));
                };
                let written = apply_patch(stored, operations).map_err(|e| TestCaseError::fail(e.to_string()))?;
                prop_assert_eq!(&written["status"], &stored["status"]);
                for key in zeabur_graph::manifest::SERVER_METADATA {
                    prop_assert_eq!(&written["metadata"][key], &stored["metadata"][key]);
                }
                let last = zeabur_graph::manifest::LAST_APPLIED;
                prop_assert_eq!(&written["metadata"]["annotations"][last], &stored["metadata"]["annotations"][last]);
                if object.target.kind=="Secret" && !object.after_from_dry_run {
                    prop_assert_eq!(&written["data"], &stored["data"]);
                    prop_assert_eq!(&written["stringData"], &stored["stringData"]);
                }
                // kube-apiserver folds a Secret's `stringData` into `data`; its dry run shows the result.
                if !object.after_from_dry_run {
                    prop_assert_eq!(Some(zeabur_graph::manifest::clean(&written)), object.after.clone(), "{}", object.target.kind);
                }
            }
        }
    }
}
