//! Which of a project's custom objects `place` leaves in Other resources, with the catalog's
//! declarations for mariadb-operator, KEDA and K8up.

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
    use zeabur_graph::placement::place;
    use zeabur_graph::{DeclaredObject, OwnerObject, Snapshot};
    use zeabur_model::readiness::{GenericStatus, Status};
    use zeabur_model::{Health, LocalObjectRef};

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
}
