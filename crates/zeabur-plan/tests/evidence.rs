//! What a plan reads from the graph's evidence: the workloads a ConfigMap change affects, and
//! what deleting a service offers to take, with shared imports, projected volumes, overlapping
//! selectors, pods whose controller chain does not resolve and old pods of a rollout.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod tests {
    use k8s_openapi::api::apps::v1::StatefulSet;
    use k8s_openapi::api::batch::v1::Job;
    use k8s_openapi::api::core::v1::{ConfigMap, Service};
    use k8s_openapi::api::networking::v1::Ingress;
    use serde_json::{Value, json};
    use zeabur_graph::{Snapshot, evidence};
    use zeabur_model::{WorkloadKind, WorkloadRef};
    use zeabur_plan::{
        Change, DataEdit, DataKind, Fetched, Input, KeptReason, ObjectName, PlanRequest, Reads,
        ResourceRef, Target, Warning, Write, owned, plan, used_since,
    };

    fn snapshot(objects: Vec<Value>) -> Snapshot {
        let mut snapshot = Snapshot {
            namespace: "shop".to_owned(),
            ..Snapshot::default()
        };
        for object in objects {
            assert!(snapshot.insert(object).unwrap());
        }
        snapshot
    }

    fn deployment(name: &str, labels: &Value, spec: &Value) -> Value {
        json!({"apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": name, "namespace": "shop", "uid": format!("{name}-uid"),
                "resourceVersion": "1"},
            "spec": {"selector": {"matchLabels": labels},
                "template": {"metadata": {"labels": labels}, "spec": spec}}})
    }

    fn container(extra: &Value) -> Value {
        let mut container = json!({"name": "app", "image": "example/app:1"});
        if let (Some(container), Some(extra)) = (container.as_object_mut(), extra.as_object()) {
            container.extend(extra.clone());
        }
        container
    }

    fn controlled_by(kind: &str, name: &str, uid: &str) -> Value {
        json!([{"apiVersion": "apps/v1", "kind": kind, "name": name, "uid": uid,
            "controller": true}])
    }

    fn replica_set(name: &str, deployment: &str) -> Value {
        json!({"apiVersion": "apps/v1", "kind": "ReplicaSet",
            "metadata": {"name": name, "namespace": "shop", "uid": format!("{name}-uid"),
                "ownerReferences": controlled_by("Deployment", deployment,
                    &format!("{deployment}-uid"))}})
    }

    fn pod(name: &str, owners: &Value, labels: &Value, spec: &Value) -> Value {
        json!({"apiVersion": "v1", "kind": "Pod",
            "metadata": {"name": name, "namespace": "shop", "labels": labels,
                "ownerReferences": owners},
            "spec": spec})
    }

    fn object(kind: &str, name: &str) -> Value {
        let mut object = json!({"apiVersion": "v1", "kind": kind,
            "metadata": {"name": name, "namespace": "shop", "resourceVersion": "7"}});
        if kind == "ConfigMap" {
            object["data"] = json!({"MODE": "on"});
        } else {
            object["type"] = json!("Opaque");
        }
        object
    }

    fn service(name: &str, selector: &Value) -> Value {
        json!({"apiVersion": "v1", "kind": "Service",
            "metadata": {"name": name, "namespace": "shop"},
            "spec": {"selector": selector, "ports": [{"port": 80}]}})
    }

    fn deployment_ref(name: &str) -> WorkloadRef {
        WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: name.to_owned(),
        }
    }

    fn names(workloads: &[WorkloadRef]) -> Vec<&str> {
        workloads.iter().map(|w| w.name.as_str()).collect()
    }

    /// `env` and `key` read `flags` into variables, `key` also through a projected volume,
    /// `projected` only through a projected volume with `credentials`, `mounted` as a ConfigMap
    /// volume, `unmounted` names it in a volume no container mounts, `other` reads nothing, and a
    /// pod made on its own imports `flags`.
    fn readers() -> Snapshot {
        let app = |extra: Value| json!({"containers": [container(&extra)]});
        let mount = json!({"volumeMounts": [{"name": "config", "mountPath": "/etc/app"}]});
        let projected = json!({"name": "config", "projected": {"sources": [
            {"configMap": {"name": "flags"}}, {"secret": {"name": "credentials"}}]}});
        let mut key = app(json!({
            "env": [{"name": "MODE", "valueFrom": {"configMapKeyRef": {"name": "flags",
                "key": "MODE"}}}],
            "volumeMounts": [{"name": "config", "mountPath": "/etc/app"}]}));
        key["volumes"] = json!([projected]);
        let mut only_projected = app(mount.clone());
        only_projected["volumes"] = json!([projected]);
        let mut mounted = app(mount);
        mounted["volumes"] = json!([{"name": "config", "configMap": {"name": "flags"}}]);
        let mut unmounted = app(json!({}));
        unmounted["volumes"] = json!([{"name": "config", "configMap": {"name": "flags"}}]);
        snapshot(vec![
            object("ConfigMap", "flags"),
            object("Secret", "credentials"),
            deployment(
                "env",
                &json!({"app": "env"}),
                &app(json!({"envFrom": [{"configMapRef": {"name": "flags"}}]})),
            ),
            deployment("key", &json!({"app": "key"}), &key),
            deployment("projected", &json!({"app": "projected"}), &only_projected),
            deployment("mounted", &json!({"app": "mounted"}), &mounted),
            deployment("unmounted", &json!({"app": "unmounted"}), &unmounted),
            deployment("other", &json!({"app": "other"}), &app(json!({}))),
            pod(
                "debug",
                &json!([]),
                &json!({"run": "debug"}),
                &app(json!({"envFrom": [{"configMapRef": {"name": "flags"}}]})),
            ),
        ])
    }

    #[test]
    fn only_subpath_readers_need_a_restart_for_mounted_files() {
        let config = json!({"name": "config", "configMap": {"name": "flags"}});
        let projected = json!({"name": "config", "projected": {"sources": [
            {"configMap": {"name": "flags"}}]}});
        let reader = |name: &str, volume: &Value, mount: Value| {
            deployment(
                name,
                &json!({"app": name}),
                &json!({
                    "containers": [container(&json!({"volumeMounts": [mount]}))],
                    "volumes": [volume, {"name": "cache", "emptyDir": {}}]
                }),
            )
        };
        let snapshot = snapshot(vec![
            object("ConfigMap", "flags"),
            reader(
                "file",
                &config,
                json!({"name": "config", "mountPath": "/mode", "subPath": "MODE"}),
            ),
            reader(
                "expr",
                &projected,
                json!({"name": "config", "mountPath": "/mode", "subPathExpr": "$(KEY)"}),
            ),
            reader(
                "dir",
                &config,
                json!({"name": "config", "mountPath": "/etc/app"}),
            ),
            reader(
                "other",
                &config,
                json!({"name": "cache", "mountPath": "/cached", "subPath": "MODE"}),
            ),
        ]);
        let request = PlanRequest {
            changes: vec![Change::Data {
                resource_version: None,
                kind: DataKind::ConfigMap,
                name: "flags".to_owned(),
                changes: vec![DataEdit::Set {
                    key: "MODE".to_owned(),
                    value: "off".to_owned(),
                }],
            }],
        };
        let planned = plan(Input::new(&snapshot, "2026-12-19T00:00:00Z"), &request).unwrap();
        assert_eq!(
            planned.warnings,
            [Warning::RestartNeeded {
                workloads: vec![deployment_ref("expr"), deployment_ref("file")],
            }]
        );
    }

    #[test]
    fn a_config_map_change_names_each_workload_that_reads_it_once() {
        let snapshot = readers();
        let request = PlanRequest {
            changes: vec![Change::Data {
                resource_version: None,
                kind: DataKind::ConfigMap,
                name: "flags".to_owned(),
                changes: vec![DataEdit::Set {
                    key: "MODE".to_owned(),
                    value: "off".to_owned(),
                }],
            }],
        };
        let planned = plan(Input::new(&snapshot, "2026-12-19T00:00:00Z"), &request).unwrap();
        assert_eq!(
            names(&planned.impact),
            ["env", "key", "mounted", "projected", "unmounted"]
        );
        let restarts: Vec<&[WorkloadRef]> = planned
            .warnings
            .iter()
            .filter_map(|w| {
                let Warning::RestartNeeded { workloads } = w else {
                    return None;
                };
                Some(workloads.as_slice())
            })
            .collect();
        assert_eq!(restarts.len(), 1);
        assert_eq!(restarts.first().map(|w| names(w)), Some(vec!["env", "key"]));
    }

    /// `web` and `canary` carry `app: web`, which Service `web` selects; Service `web-front`
    /// selects `web` alone. `api` imports `common` as `web` does, and names `web` in a variable.
    /// A pod of `web` whose ReplicaSet was not read mounts `cache`; an old pod of `canary`
    /// mounts `old-config`, which `web` mounts too; a pod of `web` itself imports `web-env`.
    fn deletion() -> Snapshot {
        let web = json!({"containers": [container(&json!({
                "envFrom": [{"configMapRef": {"name": "common"}},
                    {"secretRef": {"name": "web-env"}}],
                "volumeMounts": [{"name": "creds", "mountPath": "/etc/creds"},
                    {"name": "old", "mountPath": "/etc/old"},
                    {"name": "cache", "mountPath": "/etc/cache"}]}))],
            "volumes": [
                {"name": "creds", "projected": {"sources": [{"secret": {"name": "web-creds"}},
                    {"configMap": {"name": "web-flags"}}]}},
                {"name": "old", "configMap": {"name": "old-config"}},
                {"name": "cache", "secret": {"secretName": "cache"}}]});
        let api = json!({"containers": [container(&json!({
            "envFrom": [{"configMapRef": {"name": "common"}}, {"secretRef": {"name": "api-env"}}],
            "env": [{"name": "WEB_URL", "value": "http://web:80"}]}))]});
        let empty = json!({"containers": [container(&json!({}))]});
        snapshot(vec![
            deployment("web", &json!({"app": "web", "tier": "front"}), &web),
            deployment("canary", &json!({"app": "web", "track": "canary"}), &empty),
            deployment("api", &json!({"app": "api"}), &api),
            service("web", &json!({"app": "web"})),
            service("web-front", &json!({"tier": "front"})),
            object("ConfigMap", "common"),
            object("ConfigMap", "web-flags"),
            object("ConfigMap", "old-config"),
            object("Secret", "web-env"),
            object("Secret", "web-creds"),
            object("Secret", "cache"),
            object("Secret", "api-env"),
            replica_set("web-1", "web"),
            replica_set("canary-1", "canary"),
            pod(
                "web-1-a",
                &controlled_by("ReplicaSet", "web-1", "web-1-uid"),
                &json!({"app": "web", "tier": "front"}),
                &json!({"containers": [container(&json!({
                    "envFrom": [{"secretRef": {"name": "web-env"}}]}))]}),
            ),
            pod(
                "web-0-b",
                &controlled_by("ReplicaSet", "web-0", "web-0-uid"),
                &json!({"app": "web"}),
                &json!({"containers": [container(&json!({}))],
                    "volumes": [{"name": "cache", "secret": {"secretName": "cache"}}]}),
            ),
            pod(
                "canary-1-c",
                &controlled_by("ReplicaSet", "canary-1", "canary-1-uid"),
                &json!({"app": "web", "track": "canary"}),
                &json!({"containers": [container(&json!({}))],
                    "volumes": [{"name": "old", "configMap": {"name": "old-config"}}]}),
            ),
        ])
    }

    #[test]
    fn deleting_a_service_offers_only_what_no_other_workload_or_pod_uses() {
        let snapshot = deletion();
        let found = owned(&snapshot, &evidence(&snapshot), &[], &deployment_ref("web"));
        let offered: Vec<&str> = found
            .offered
            .iter()
            .map(|(_, name)| name.as_str())
            .collect();
        assert_eq!(offered, ["web-front", "web-flags", "web-env", "web-creds"]);
        let shared: Vec<(String, Vec<&str>, Vec<&str>)> = found
            .stays
            .iter()
            .filter_map(|w| {
                let Warning::Stays {
                    object: ObjectName { kind, name },
                    reason: KeptReason::Shared,
                    workloads,
                    pods,
                    ..
                } = w
                else {
                    return None;
                };
                Some((
                    format!("{kind}/{name}"),
                    names(workloads),
                    pods.iter().map(String::as_str).collect(),
                ))
            })
            .collect();
        assert_eq!(
            shared,
            [
                ("Service/web".to_owned(), vec!["canary"], vec!["web-0-b"]),
                ("ConfigMap/common".to_owned(), vec!["api"], vec![]),
                ("ConfigMap/old-config".to_owned(), vec!["canary"], vec![]),
                ("Secret/cache".to_owned(), vec![], vec!["web-0-b"]),
            ]
        );
    }

    fn mixed_ingress(resource_default: bool) -> Value {
        let web = json!({"service": {"name": "web", "port": {"number": 80}}});
        let bucket =
            json!({"resource": {"apiGroup": "example.com", "kind": "Bucket", "name": "assets"}});
        let (default, path) = if resource_default {
            (bucket, web)
        } else {
            (web, bucket)
        };
        json!({"apiVersion": "networking.k8s.io/v1", "kind": "Ingress",
        "metadata": {"name": "public", "namespace": "shop", "uid": "route", "resourceVersion": "7"},
        "spec": {"defaultBackend": default, "rules": [{"http": {"paths": [
            {"path": "/", "pathType": "Prefix", "backend": path}
        ]}}]}})
    }

    fn routes_elsewhere(warning: &Warning) -> bool {
        matches!(warning, Warning::Stays { object, reason: KeptReason::RoutesElsewhere, .. }
            if object.kind == "Ingress" && object.name == "public")
    }

    #[test]
    fn the_rest_of_a_deletion_keeps_an_ingress_with_a_resource_path() {
        let ingress = mixed_ingress(false);
        let snapshot = snapshot(vec![ingress.clone()]);
        let delete = |uid: &str| Write::Delete {
            uid: Some(uid.to_owned()),
            resource_version: None,
        };
        let service = (Target::of::<Service>("web"), delete("service-uid"));
        let route = (Target::of::<Ingress>("public"), delete("route"));
        let read = [Fetched {
            resource: route.0.resource(),
            name: "public".to_owned(),
            object: ingress,
        }];
        let input = Input {
            reads: &Reads {
                objects: &read,
                ..Reads::default()
            },
            ..Input::new(&snapshot, "2026-11-06T00:00:00Z")
        };
        let used = used_since(input, &[(&service.0, &service.1)], &[(&route.0, &route.1)]);
        assert_eq!(used, Ok(Some(0)));
    }

    /// Given a StatefulSet of `OpenKruise` and one of Kubernetes with its name
    /// that reads flags, then a plan for the first says nothing of the second, and the deletion of
    /// flags names it.
    #[test]
    fn a_plan_for_a_workload_of_another_group_is_not_for_the_service_with_its_name() {
        let reads_flags = json!({"containers": [container(&json!({"envFrom": [
                {"configMapRef": {"name": "flags"}}]}))]});
        let web = json!({"apiVersion": "apps/v1", "kind": "StatefulSet",
            "metadata": {"name": "web", "namespace": "shop", "uid": "web-uid"},
            "spec": {"serviceName": "web", "selector": {"matchLabels": {"app": "web"}},
                "template": {"metadata": {"labels": {"app": "web"}}, "spec": reads_flags}}});
        let snapshot = snapshot(vec![object("ConfigMap", "flags"), web]);
        let kruise = json!({"apiVersion": "apps.kruise.io/v1beta1", "kind": "StatefulSet",
            "metadata": {"name": "web", "namespace": "shop", "uid": "kruise-uid",
                "resourceVersion": "7"},
            "spec": {"replicas": 1}});
        let sets = ResourceRef {
            group: "apps.kruise.io".to_owned(),
            version: "v1beta1".to_owned(),
            resource: "statefulsets".to_owned(),
        };
        let read = [Fetched {
            resource: sets.clone(),
            name: "web".to_owned(),
            object: kruise,
        }];
        let planned = |changes: Vec<Change>| {
            let input = Input {
                reads: &Reads {
                    objects: &read,
                    ..Reads::default()
                },
                ..Input::new(&snapshot, "2026-12-19T00:00:00Z")
            };
            plan(input, &PlanRequest { changes }).unwrap()
        };
        let delete = |resource: ResourceRef, name: &str| Change::Delete {
            resource,
            name: name.to_owned(),
            resource_version: None,
            uid: None,
            owned: false,
            with: None,
        };
        let edit = Change::Edit {
            resource: sets.clone(),
            name: "web".to_owned(),
            yaml: "apiVersion: apps.kruise.io/v1beta1\nkind: StatefulSet\n\
                   metadata: {name: web, namespace: shop}\nspec: {replicas: 2}\n"
                .to_owned(),
            base: None,
            spec_only: false,
            generated: false,
        };
        let alone = planned(vec![delete(sets.clone(), "web")]).impact;
        let edited = planned(vec![edit]).impact;
        let flags = Target::of::<ConfigMap>("flags").resource();
        let both = planned(vec![delete(sets, "web"), delete(flags, "flags")]);
        let warned = both.warnings.contains(&Warning::StillUsed {
            target: ObjectName {
                kind: "ConfigMap".to_owned(),
                name: "flags".to_owned(),
            },
            workloads: vec![WorkloadRef {
                kind: WorkloadKind::StatefulSet,
                name: "web".to_owned(),
            }],
        });
        assert_eq!((alone, edited, warned), (vec![], vec![], true));
    }

    /// Given a service with two owners that reads flags, then the garbage collector deletes it,
    /// and flags loses its user, only when the plan deletes both owners.
    #[test]
    fn a_workload_goes_only_with_the_last_of_its_owners() {
        let owner = |name: &str| {
            json!({"apiVersion": "v1", "kind": "ConfigMap",
                "metadata": {"name": name, "namespace": "shop", "uid": format!("{name}-uid"),
                    "resourceVersion": "7"}})
        };
        let mut web = deployment(
            "web",
            &json!({"app": "web"}),
            &json!({"containers": [container(&json!({"envFrom": [
                {"configMapRef": {"name": "flags"}}]}))]}),
        );
        web["metadata"]["ownerReferences"] = ["first", "second"]
            .map(|name| {
                json!({"apiVersion": "v1", "kind": "ConfigMap", "name": name,
                    "uid": format!("{name}-uid")})
            })
            .into();
        let snapshot = snapshot(vec![owner("first"), owner("second"), owner("flags"), web]);
        let still_used = |deleted: &[&str]| {
            let changes = deleted
                .iter()
                .map(|name| Change::Delete {
                    resource: Target::of::<ConfigMap>(name).resource(),
                    name: (*name).to_owned(),
                    resource_version: None,
                    uid: None,
                    owned: false,
                    with: None,
                })
                .collect();
            let input = Input::new(&snapshot, "2026-12-19T00:00:00Z");
            let planned = plan(input, &PlanRequest { changes }).unwrap();
            planned
                .warnings
                .iter()
                .any(|w| matches!(w, Warning::StillUsed { target, .. } if target.name == "flags"))
        };
        assert!(still_used(&["first", "flags"]));
        assert!(!still_used(&["first", "second", "flags"]));
    }

    /// Given flags left to delete and a pod that reads it, whose controller is gone or of
    /// `OpenKruise`, then the pod counts as another user unless this plan deleted that controller
    /// and nothing else owns the pod.
    #[test]
    fn the_rest_of_a_deletion_knows_the_pods_of_a_workload_of_any_kind() {
        let reads_flags = json!({"containers": [container(&json!({"envFrom": [
                {"configMapRef": {"name": "flags"}}]}))]});
        let delete = |uid: Option<&str>| Write::Delete {
            uid: uid.map(str::to_owned),
            resource_version: None,
        };
        let flags = (Target::of::<ConfigMap>("flags"), delete(None));
        let mut kruise = Target::of::<StatefulSet>("web");
        kruise.api_version = "apps.kruise.io/v1beta1".to_owned();
        for target in [kruise, Target::of::<Job>("web")] {
            let web = json!({"apiVersion": target.api_version, "kind": target.kind,
                "name": "web", "uid": "web-uid", "controller": true});
            let other = json!({"apiVersion": "v1", "kind": "ConfigMap",
                "name": "keeper", "uid": "keeper-uid"});
            let used = [
                (json!([web]), "web-uid"),
                (json!([web]), "another-uid"),
                (json!([web, other]), "web-uid"),
            ]
            .map(|(owners, uid)| {
                let snapshot = snapshot(vec![
                    object("ConfigMap", "flags"),
                    pod("web-0", &owners, &json!({"app": "web"}), &reads_flags),
                ]);
                let input = Input::new(&snapshot, "2026-12-19T00:00:00Z");
                let deleted = delete(Some(uid));
                used_since(input, &[(&target, &deleted)], &[(&flags.0, &flags.1)])
            });
            let expected = [Ok(None), Ok(Some(0)), Ok(Some(0))];
            assert_eq!(used, expected, "{}", target.api_version);
        }
    }

    #[test]
    fn deleting_a_service_keeps_an_ingress_with_a_resource_default() {
        let labels = json!({"app": "web"});
        let snapshot = snapshot(vec![
            deployment(
                "web",
                &labels,
                &json!({"containers": [container(&json!({}))]}),
            ),
            service("web", &labels),
            mixed_ingress(true),
        ]);
        let found = owned(&snapshot, &evidence(&snapshot), &[], &deployment_ref("web"));
        assert!(found.offered.iter().any(|(_, name)| name == "web"));
        assert!(!found.offered.iter().any(|(_, name)| name == "public"));
        assert!(found.stays.iter().any(routes_elsewhere));
    }

    #[test]
    fn deleting_any_claim_of_a_claim_template_names_its_stateful_set() {
        let claim = |name: &str| {
            json!({"apiVersion": "v1", "kind": "PersistentVolumeClaim",
                "metadata": {"name": name, "namespace": "shop", "resourceVersion": "3"},
                "spec": {"accessModes": ["ReadWriteOnce"],
                    "resources": {"requests": {"storage": "1Gi"}}}})
        };
        let snapshot = snapshot(vec![
            json!({"apiVersion": "apps/v1", "kind": "StatefulSet",
                "metadata": {"name": "db", "namespace": "shop", "uid": "db-uid"},
                "spec": {"serviceName": "db", "selector": {"matchLabels": {"app": "db"}},
                    "template": {"metadata": {"labels": {"app": "db"}},
                        "spec": {"containers": [container(&json!({"volumeMounts": [
                            {"name": "data", "mountPath": "/data"}]}))]}},
                    "volumeClaimTemplates": [{"metadata": {"name": "data"}}]}}),
            claim("data-db-0"),
            claim("data-db-1"),
        ]);
        let request = PlanRequest {
            changes: vec![Change::Delete {
                resource: ResourceRef {
                    group: String::new(),
                    version: "v1".to_owned(),
                    resource: "persistentvolumeclaims".to_owned(),
                },
                name: "data-db-1".to_owned(),
                resource_version: None,
                uid: None,
                owned: false,
                with: None,
            }],
        };
        let planned = plan(Input::new(&snapshot, "2026-12-19T00:00:00Z"), &request).unwrap();
        let users: Vec<&[WorkloadRef]> = planned
            .warnings
            .iter()
            .filter_map(|w| {
                let Warning::StillUsed { workloads, .. } = w else {
                    return None;
                };
                Some(workloads.as_slice())
            })
            .collect();
        assert_eq!(users.first().map(|w| names(w)), Some(vec!["db"]));
    }
}
