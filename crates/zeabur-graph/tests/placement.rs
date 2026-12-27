//! What `place` says each object of a project belongs to, how the objects relate, and which custom
//! objects it leaves in Other resources, with the catalog's declarations for mariadb-operator, KEDA
//! and K8up.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod tests {
    use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
    use serde_json::{Value, from_value, json};
    use zeabur_catalog_format::placement::Placement as Declaration;
    use zeabur_graph::placement::{Input, LISTED_KINDS};
    use zeabur_graph::{DeclaredObject, OwnerObject, Snapshot};
    use zeabur_model::http_route::HttpRoute;
    use zeabur_model::placement::{
        KindRef, PlacedObject, ProjectPlacement, RelationTarget, RootKind, UnplacedReason,
    };
    use zeabur_model::readiness::{GenericStatus, Status};
    use zeabur_model::{Health, LocalObjectRef, RelationKind};

    const NS: &str = "shop";

    /// The declarations as the catalog's mariadb-operator, KEDA and K8up components write them.
    fn declarations() -> Vec<Declaration> {
        from_value(json!([
            {"apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "Backup", "capability": "backups",
             "parent": {"name": {"path": "spec.mariaDbRef.name",
                                 "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB"}},
             "run": {"unlessSet": "spec.schedule"}},
            {"apiVersion": "keda.sh/v1alpha1", "kind": "ScaledObject", "capability": "scaling",
             "parent": {"ref": {"path": "spec.scaleTargetRef",
                                "default": {"apiVersion": "apps/v1", "kind": "Deployment"}}}},
            {"apiVersion": "k8up.io/v1", "kind": "Schedule", "capability": "backups",
             "parent": {"selects": {"apiVersion": "v1", "kind": "PersistentVolumeClaim",
                                    "selectorsPath": "spec.backup.labelSelectors",
                                    "matchAnnotations": {"k8up.io/backup": "true"}}}},
            {"apiVersion": "k8up.io/v1", "kind": "Backup", "capability": "backups",
             "parent": {"selects": {"apiVersion": "v1", "kind": "PersistentVolumeClaim",
                                    "selectorsPath": "spec.labelSelectors",
                                    "matchAnnotations": {"k8up.io/backup": "true"}}},
             "run": {}},
            {"apiVersion": "k8up.io/v1", "kind": "Restore", "capability": "backups",
             "parent": {"name": {"path": "spec.restoreMethod.folder.claimName",
                                 "apiVersion": "v1", "kind": "PersistentVolumeClaim"}},
             "run": {}}
        ]))
        .unwrap()
    }

    /// The placement of `snapshot` when every kind was read.
    fn place(snapshot: &Snapshot, declarations: &[Declaration]) -> ProjectPlacement {
        place_without(snapshot, declarations, &[])
    }

    /// The placement of `snapshot` when `unread` (kinds) could not be listed.
    fn place_without(
        snapshot: &Snapshot,
        declarations: &[Declaration],
        unread: &[&str],
    ) -> ProjectPlacement {
        let read_kinds = LISTED_KINDS
            .iter()
            .map(|k| KindRef::new(k.group, k.kind))
            .chain(declarations.iter().map(|d| {
                let group = d.api_version.split('/').next().unwrap();
                KindRef::new(group, &d.kind)
            }))
            .filter(|kind| !unread.contains(&kind.kind.as_str()))
            .collect();
        zeabur_graph::placement::place(&Input {
            snapshot,
            http_routes: &[],
            declarations,
            read_kinds: &read_kinds,
        })
    }

    fn placed<'p>(placement: &'p ProjectPlacement, kind: &str, name: &str) -> &'p PlacedObject {
        placement
            .objects
            .iter()
            .find(|o| o.object.kind == kind && o.object.name == name)
            .unwrap_or_else(|| panic!("{kind} {name} is not listed"))
    }

    /// The roots of an object, each as its kind and name.
    fn roots<'p>(
        placement: &'p ProjectPlacement,
        kind: &str,
        name: &str,
    ) -> Vec<(RootKind, &'p str)> {
        placed(placement, kind, name)
            .roots
            .iter()
            .map(|root| (root.kind, root.object.name.as_str()))
            .collect()
    }

    fn reason<'p>(placement: &'p ProjectPlacement, kind: &str, name: &str) -> &'p UnplacedReason {
        &placed(placement, kind, name)
            .unplaced
            .as_ref()
            .unwrap()
            .reason
    }

    /// The relations of the object `name` of `kind`, as `from -kind-> to` with the field paths.
    fn relations(placement: &ProjectPlacement, kind: &str, name: &str) -> Vec<Value> {
        placement
            .relations
            .iter()
            .filter(|r| {
                [&r.from, &r.to]
                    .iter()
                    .any(|o| o.kind == kind && o.name == name)
            })
            .map(|r| serde_json::to_value(r).unwrap())
            .collect()
    }

    /// Metadata of `name`, created at minute `minute`, with a controller `owner`
    /// (`apiVersion`, kind, name).
    fn meta(name: &str, minute: u8, owner: Option<(&str, &str, &str)>) -> Value {
        let mut meta = json!({
            "name": name,
            "namespace": NS,
            "uid": format!("uid-{name}"),
            "creationTimestamp": format!("2026-12-01T10:{minute:02}:00Z"),
        });
        if let Some((api_version, kind, owner)) = owner {
            meta["ownerReferences"] = json!([{
                "apiVersion": api_version, "kind": kind, "name": owner,
                "uid": format!("uid-{owner}"), "controller": true,
            }]);
        }
        meta
    }

    fn declared(
        api_version: &str,
        kind: &str,
        metadata: Value,
        spec: &Value,
        conditions: &Value,
    ) -> DeclaredObject {
        let object = json!({
            "apiVersion": api_version, "kind": kind, "metadata": metadata,
            "spec": spec, "status": {"conditions": conditions},
        });
        DeclaredObject {
            api_version: api_version.to_owned(),
            kind: kind.to_owned(),
            resource: format!("{}s", kind.to_lowercase()),
            metadata: from_value(metadata).unwrap(),
            status: from_value(object["status"].clone()).unwrap(),
            object,
        }
    }

    fn snapshot(objects: Vec<Value>) -> Snapshot {
        let mut snapshot = Snapshot {
            namespace: NS.to_owned(),
            ..Snapshot::default()
        };
        for object in objects {
            assert!(snapshot.insert(object).unwrap());
        }
        snapshot
    }

    fn deployment(name: &str) -> Value {
        json!({"apiVersion": "apps/v1", "kind": "Deployment", "metadata": meta(name, 0, None),
               "spec": {"selector": {"matchLabels": {"app": name}},
                        "template": {"metadata": {"labels": {"app": name}},
                                     "spec": {"containers": [{"name": "app", "image": "nginx"}]}}}})
    }

    fn claim(name: &str, annotations: Value) -> Value {
        let mut metadata = meta(name, 0, None);
        metadata["annotations"] = annotations;
        json!({"apiVersion": "v1", "kind": "PersistentVolumeClaim", "metadata": metadata})
    }

    fn mariadb(name: &str) -> OwnerObject {
        OwnerObject {
            api_version: "k8s.mariadb.com/v1alpha1".to_owned(),
            kind: "MariaDB".to_owned(),
            resource: "mariadbs".to_owned(),
            metadata: from_value::<ObjectMeta>(meta(name, 0, None)).unwrap(),
            status: Some(GenericStatus::default()),
        }
    }

    #[test]
    fn a_mariadb_backup_goes_with_the_database_its_field_names() {
        let mut snapshot = snapshot(vec![]);
        snapshot.owners.push(mariadb("db"));
        snapshot.declared.push(declared(
            "k8s.mariadb.com/v1alpha1",
            "Backup",
            meta("nightly-once", 1, None),
            &json!({"mariaDbRef": {"name": "db"}}),
            &json!([]),
        ));

        let placement = place(&snapshot, &declarations());

        assert_eq!(placement.other, []);
    }

    #[test]
    fn a_scaled_object_goes_with_the_deployment_it_targets() {
        let mut snapshot = snapshot(vec![deployment("web")]);
        snapshot.declared.push(declared(
            "keda.sh/v1alpha1",
            "ScaledObject",
            meta("web", 1, None),
            &json!({"scaleTargetRef": {"name": "web"}}),
            &json!([]),
        ));

        let placement = place(&snapshot, &declarations());

        assert_eq!(placement.other, []);
    }

    #[test]
    fn a_k8up_schedule_goes_with_the_volume_it_selects() {
        let mut snapshot = snapshot(vec![
            claim("data", json!({"k8up.io/backup": "true"})),
            claim("cache", json!({})),
        ]);
        snapshot.declared.push(declared(
            "k8up.io/v1",
            "Schedule",
            meta("daily", 0, None),
            &json!({"backup": {}}),
            &json!([]),
        ));

        let placement = place(&snapshot, &declarations());

        assert_eq!(placement.other, []);
    }

    #[test]
    fn an_object_whose_parent_is_missing_is_in_other_resources_until_the_parent_exists() {
        let scaled = declared(
            "keda.sh/v1alpha1",
            "ScaledObject",
            meta("worker", 1, None),
            &json!({"scaleTargetRef": {"name": "worker"}}),
            &json!([]),
        );
        let mut before = snapshot(vec![]);
        before.declared.push(scaled.clone());

        let placement = place(&before, &declarations());

        let other: Vec<&LocalObjectRef> = placement.other.iter().map(|o| &o.object).collect();
        assert_eq!(
            other,
            [&LocalObjectRef::new("keda.sh", "ScaledObject", "worker")]
        );

        let mut after = snapshot(vec![deployment("worker")]);
        after.declared.push(scaled);

        let placement = place(&after, &declarations());

        assert_eq!(placement.other, []);
    }

    #[test]
    fn a_failing_object_in_other_resources_shows_red() {
        let mut snapshot = snapshot(vec![deployment("web")]);
        snapshot.declared.push(declared(
            "keda.sh/v1alpha1",
            "ScaledObject",
            meta("gone", 1, None),
            &json!({"scaleTargetRef": {"name": "gone"}}),
            &json!([{"type": "Stalled", "status": "True"}]),
        ));

        let placement = place(&snapshot, &declarations());

        assert_eq!(
            placement.other[0].readiness.map(|r| r.status),
            Some(Status::Failed)
        );
        assert_eq!(placement.other[0].health, Health::Fail);
    }

    #[test]
    fn an_external_secret_goes_with_the_secret_a_service_reads() {
        let mut web = deployment("web");
        web["spec"]["template"]["spec"]["containers"][0]["envFrom"] =
            json!([{"secretRef": {"name": "db"}}]);
        let mut snapshot = snapshot(vec![
            web,
            json!({"apiVersion": "v1", "kind": "Secret", "type": "Opaque",
                   "metadata": meta("db", 0, Some(("external-secrets.io/v1", "ExternalSecret", "db")))}),
        ]);
        snapshot.owners.push(OwnerObject {
            api_version: "external-secrets.io/v1".to_owned(),
            kind: "ExternalSecret".to_owned(),
            resource: "externalsecrets".to_owned(),
            metadata: from_value::<ObjectMeta>(meta("db", 0, None)).unwrap(),
            status: Some(GenericStatus::default()),
        });

        let placement = place(&snapshot, &declarations());

        assert_eq!(placement.other, []);
    }

    fn service(name: &str, selector: &Value) -> Value {
        json!({"apiVersion": "v1", "kind": "Service", "metadata": meta(name, 0, None),
               "spec": {"selector": selector}})
    }

    fn secret(name: &str, owner: Option<(&str, &str, &str)>) -> Value {
        json!({"apiVersion": "v1", "kind": "Secret", "type": "Opaque",
               "metadata": meta(name, 0, owner)})
    }

    fn ingress(name: &str, service: &str, tls: &str) -> Value {
        json!({"apiVersion": "networking.k8s.io/v1", "kind": "Ingress",
               "metadata": meta(name, 0, None),
               "spec": {"tls": [{"hosts": ["a.example"], "secretName": tls}],
                        "rules": [{"host": "a.example", "http": {"paths": [
                            {"path": "/", "pathType": "Prefix",
                             "backend": {"service": {"name": service, "port": {"number": 80}}}}]}}]}})
    }

    /// `workload` with the containers' `envFrom` importing Secret `secret`.
    fn importing(mut workload: Value, secret: &str) -> Value {
        workload["spec"]["template"]["spec"]["containers"][0]["envFrom"] =
            json!([{"secretRef": {"name": secret}}]);
        workload
    }

    fn object(kind: &str, group: &str, name: &str) -> LocalObjectRef {
        LocalObjectRef::new(group, kind, name)
    }

    #[test]
    fn a_domain_goes_with_the_service_through_the_objects_between_them() {
        let snapshot = snapshot(vec![
            deployment("web"),
            service("web-http", &json!({"app": "web"})),
            ingress("web-domain", "web-http", "web-tls"),
            secret("web-tls", None),
        ]);

        let placement = place(&snapshot, &[]);

        let tls = placed(&placement, "Secret", "web-tls");
        assert_eq!(
            serde_json::to_value(&tls.roots).unwrap(),
            json!([{"kind": "service",
                    "object": {"group": "apps", "kind": "Deployment", "name": "web"},
                    "rule": "route",
                    "through": {"group": "networking.k8s.io", "kind": "Ingress",
                                "name": "web-domain"}}])
        );
        assert_eq!(tls.unplaced, None);
        let ingress = json!({"group": "networking.k8s.io", "kind": "Ingress",
                             "name": "web-domain"});
        assert_eq!(
            relations(&placement, "Ingress", "web-domain"),
            [
                json!({"from": ingress, "to": {"group": "", "kind": "Secret", "name": "web-tls"},
                       "kind": "route", "fieldPaths": ["spec.tls[0].secretName"],
                       "target": "found"}),
                json!({"from": ingress, "to": {"group": "", "kind": "Service", "name": "web-http"},
                       "kind": "route",
                       "fieldPaths": ["spec.rules[0].http.paths[0].backend.service"],
                       "target": "found"}),
            ]
        );
    }

    #[test]
    fn a_shared_secret_belongs_to_each_service_that_reads_it() {
        let snapshot = snapshot(vec![
            importing(deployment("api"), "keys"),
            importing(deployment("web"), "keys"),
            secret("keys", None),
        ]);

        let placement = place(&snapshot, &[]);

        assert_eq!(
            roots(&placement, "Secret", "keys"),
            [(RootKind::Service, "api"), (RootKind::Service, "web")]
        );
        assert_eq!(
            roots(&placement, "Deployment", "api"),
            [(RootKind::Service, "api")]
        );
    }

    #[test]
    fn a_database_secret_that_a_service_reads_belongs_to_both() {
        let mut snapshot = snapshot(vec![
            importing(deployment("web"), "db-app"),
            secret(
                "db-app",
                Some(("k8s.mariadb.com/v1alpha1", "MariaDB", "db")),
            ),
            secret(
                "db-root",
                Some(("k8s.mariadb.com/v1alpha1", "MariaDB", "db")),
            ),
        ]);
        snapshot.owners.push(mariadb("db"));

        let placement = place(&snapshot, &[]);

        assert_eq!(
            roots(&placement, "Secret", "db-app"),
            [(RootKind::Service, "web"), (RootKind::Database, "db")]
        );
        assert_eq!(
            roots(&placement, "Secret", "db-root"),
            [(RootKind::Database, "db")]
        );
        assert_eq!(
            roots(&placement, "MariaDB", "db"),
            [(RootKind::Database, "db")]
        );
        assert_eq!(
            placed(&placement, "Secret", "db-app").made_by,
            Some(object("MariaDB", "k8s.mariadb.com", "db"))
        );
    }

    /// `CloudNativePG` makes pods without a workload: what a pod names is a relation of the
    /// Cluster, and the pods are counted, not listed.
    #[test]
    fn what_only_a_generated_pod_names_is_a_relation_of_the_object_that_made_it() {
        let cluster = ("postgresql.cnpg.io/v1", "Cluster", "pg");
        let mut snapshot = snapshot(vec![
            json!({"apiVersion": "v1", "kind": "Pod", "metadata": meta("pg-1", 0, Some(cluster)),
                   "spec": {"containers": [{"name": "postgres", "image": "pg"}],
                            "volumes": [{"name": "tuning", "configMap": {"name": "tuning"}}]}}),
            json!({"apiVersion": "v1", "kind": "ConfigMap", "metadata": meta("tuning", 0, None)}),
        ]);
        snapshot.owners.push(OwnerObject {
            api_version: cluster.0.to_owned(),
            kind: cluster.1.to_owned(),
            resource: "clusters".to_owned(),
            metadata: from_value(meta("pg", 0, None)).unwrap(),
            status: Some(GenericStatus::default()),
        });

        let placement = place(&snapshot, &[]);

        assert!(placement.objects.iter().all(|o| o.object.kind != "Pod"));
        assert_eq!(
            serde_json::to_value(&placed(&placement, "Cluster", "pg").generated).unwrap(),
            json!([{"group": "", "kind": "Pod", "count": 1}])
        );
        assert_eq!(
            roots(&placement, "ConfigMap", "tuning"),
            [(RootKind::Database, "pg")]
        );
        assert_eq!(
            relations(&placement, "ConfigMap", "tuning"),
            [
                json!({"from": {"group": "postgresql.cnpg.io", "kind": "Cluster", "name": "pg"},
                    "to": {"group": "", "kind": "ConfigMap", "name": "tuning"},
                    "kind": "volume",
                    "fieldPaths": ["spec.volumes[name=tuning].configMap"],
                    "heldBy": {"group": "", "kind": "Pod", "name": "pg-1"},
                    "target": "found"})
            ]
        );
    }

    #[test]
    fn a_schedule_goes_with_the_volume_and_the_service_that_mounts_it() {
        let mut web = deployment("web");
        web["spec"]["template"]["spec"]["volumes"] =
            json!([{"name": "data", "persistentVolumeClaim": {"claimName": "data"}}]);
        let mut snapshot = snapshot(vec![web, claim("data", json!({"k8up.io/backup": "true"}))]);
        snapshot.declared.push(declared(
            "k8up.io/v1",
            "Schedule",
            meta("daily", 0, None),
            &json!({"backup": {"labelSelectors": []}}),
            &json!([]),
        ));

        let placement = place(&snapshot, &declarations());

        assert_eq!(
            roots(&placement, "Schedule", "daily"),
            [(RootKind::Service, "web"), (RootKind::Volume, "data")]
        );
        assert_eq!(
            relations(&placement, "Schedule", "daily"),
            [
                json!({"from": {"group": "k8up.io", "kind": "Schedule", "name": "daily"},
                    "to": {"group": "", "kind": "PersistentVolumeClaim", "name": "data"},
                    "kind": "declared", "fieldPaths": ["spec.backup.labelSelectors"],
                    "target": "found"})
            ]
        );
    }

    /// A custom object that writes configuration for two services, one of which it controls, does
    /// not tie the other service to what it makes for the first.
    #[test]
    fn a_service_does_not_take_what_an_owner_of_another_service_makes() {
        let app = ("example.com/v1", "App", "suite");
        let mut worker = deployment("worker");
        worker["metadata"] = meta("worker", 0, Some(app));
        let mut snapshot = snapshot(vec![
            worker,
            importing(deployment("web"), "suite-public"),
            secret("suite-public", Some(app)),
            secret("suite-private", Some(app)),
        ]);
        snapshot.owners.push(OwnerObject {
            api_version: app.0.to_owned(),
            kind: app.1.to_owned(),
            resource: "apps".to_owned(),
            metadata: from_value(meta("suite", 0, None)).unwrap(),
            status: Some(GenericStatus::default()),
        });

        let placement = place(&snapshot, &[]);

        assert_eq!(
            roots(&placement, "Secret", "suite-private"),
            [(RootKind::Owner, "suite")]
        );
        assert_eq!(
            roots(&placement, "Secret", "suite-public"),
            [(RootKind::Service, "web"), (RootKind::Owner, "suite")]
        );
        assert_eq!(placement.other, []);
    }

    #[test]
    fn an_object_without_a_place_says_why() {
        let mut snapshot = snapshot(vec![
            secret("unused", None),
            service("old", &json!({"app": "gone"})),
            service("by-hand", &json!({})),
            ingress("old-domain", "removed", "old-tls"),
            secret("old-tls", None),
        ]);
        snapshot.declared.push(declared(
            "keda.sh/v1alpha1",
            "ScaledObject",
            meta("worker", 1, None),
            &json!({"scaleTargetRef": {"name": "worker"}}),
            &json!([]),
        ));

        let placement = place(&snapshot, &declarations());

        assert_eq!(
            reason(&placement, "Secret", "unused"),
            &UnplacedReason::NotReferenced
        );
        assert_eq!(
            reason(&placement, "Service", "old"),
            &UnplacedReason::SelectsNothing {
                field_path: Some("spec.selector".to_owned())
            }
        );
        assert_eq!(
            reason(&placement, "Service", "by-hand"),
            &UnplacedReason::NamesNothing
        );
        assert_eq!(
            reason(&placement, "Ingress", "old-domain"),
            &UnplacedReason::Missing {
                object: object("Service", "", "removed"),
                field_path: "spec.rules[0].http.paths[0].backend.service".to_owned(),
            }
        );
        assert_eq!(
            reason(&placement, "Secret", "old-tls"),
            &UnplacedReason::OnlyTiedTo {
                object: object("Ingress", "networking.k8s.io", "old-domain")
            }
        );
        assert_eq!(
            serde_json::to_value(&placed(&placement, "ScaledObject", "worker").unplaced).unwrap(),
            json!({"reason": {"type": "missing",
                              "object": {"group": "apps", "kind": "Deployment", "name": "worker"},
                              "fieldPath": "spec.scaleTargetRef"},
                   "tiedBy": [{"kind": "scaleTarget", "fieldPath": "spec.scaleTargetRef"}]})
        );
    }

    #[test]
    fn a_kind_that_was_not_read_leaves_the_place_unknown() {
        let snapshot = snapshot(vec![
            secret("keys", None),
            ingress("domain", "web", "web-tls"),
            secret("web-tls", None),
        ]);

        let placement = place_without(&snapshot, &[], &["Deployment", "Service"]);

        assert_eq!(
            reason(&placement, "Secret", "keys"),
            &UnplacedReason::UnreadKinds {
                kinds: vec![KindRef::new("apps", "Deployment")]
            }
        );
        assert_eq!(
            reason(&placement, "Ingress", "domain"),
            &UnplacedReason::UnreadParent {
                object: object("Service", "", "web"),
                field_path: "spec.rules[0].http.paths[0].backend.service".to_owned(),
            }
        );
        let backend = placement
            .relations
            .iter()
            .find(|r| r.to.kind == "Service")
            .unwrap();
        assert_eq!(backend.target, RelationTarget::Unknown);
    }

    /// The owner reference of a Secret names a replaced Deployment by its old uid: the new one of
    /// the same name is not its owner.
    #[test]
    fn an_owner_replaced_by_another_of_its_name_is_missing() {
        let mut left = secret("left", Some(("apps/v1", "Deployment", "web")));
        left["metadata"]["ownerReferences"][0]["uid"] = json!("uid-old");
        let snapshot = snapshot(vec![deployment("web"), left]);

        let placement = place(&snapshot, &[]);

        assert_eq!(roots(&placement, "Secret", "left"), []);
        assert_eq!(
            reason(&placement, "Secret", "left"),
            &UnplacedReason::Missing {
                object: object("Deployment", "apps", "web"),
                field_path: "metadata.ownerReferences".to_owned(),
            }
        );
    }

    #[test]
    fn a_connection_read_from_a_variable_ties_nothing() {
        let mut web = deployment("web");
        web["spec"]["template"]["spec"]["containers"][0]["env"] =
            json!([{"name": "API_URL", "value": "http://api-http.shop.svc:80"}]);
        let snapshot = snapshot(vec![
            web,
            deployment("api"),
            service("api-http", &json!({"app": "api"})),
        ]);

        let placement = place(&snapshot, &[]);

        assert_eq!(
            roots(&placement, "Service", "api-http"),
            [(RootKind::Service, "api")]
        );
        let kinds: Vec<RelationKind> = placement.relations.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, [RelationKind::Selector]);
    }

    #[test]
    fn an_http_route_goes_with_the_service_it_sends_to() {
        let snapshot = snapshot(vec![
            deployment("web"),
            service("web-http", &json!({"app": "web"})),
        ]);
        let route = HttpRoute::from_value(json!({
            "apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
            "metadata": meta("web-route", 0, None),
            "spec": {"rules": [{"backendRefs": [{"name": "web-http", "port": 80}]}]}
        }))
        .unwrap();

        let placement = zeabur_graph::placement::place(&Input {
            snapshot: &snapshot,
            http_routes: &[route],
            declarations: &[],
            read_kinds: &std::collections::BTreeSet::new(),
        });

        assert_eq!(
            roots(&placement, "HTTPRoute", "web-route"),
            [(RootKind::Service, "web")]
        );
    }
}
