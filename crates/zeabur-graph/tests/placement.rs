//! Where `place` puts the objects of a project, with the catalog's declarations for
//! mariadb-operator, KEDA and K8up.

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
    use zeabur_model::placement::{
        Capability, PlacedItem, PlacedRoot, PlacementRule, ProjectPlacement, RootRole,
    };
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

    /// A Job created at `minute`, failed or complete.
    fn job(name: &str, minute: u8, owner: (&str, &str, &str), failed: bool) -> Value {
        let condition = if failed { "Failed" } else { "Complete" };
        json!({"apiVersion": "batch/v1", "kind": "Job", "metadata": meta(name, minute, Some(owner)),
               "spec": {"template": {"spec": {"containers": [{"name": "run", "image": "busybox"}]}}},
               "status": {"conditions": [{"type": condition, "status": "True"}]}})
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

    fn root<'a>(placement: &'a ProjectPlacement, kind: &str, name: &str) -> &'a PlacedRoot {
        placement
            .roots
            .iter()
            .find(|r| r.object.kind == kind && r.object.name == name)
            .unwrap_or_else(|| panic!("no root {kind}/{name} in {placement:#?}"))
    }

    fn tab(root: &PlacedRoot, capability: Capability) -> &[PlacedItem] {
        root.tabs
            .iter()
            .find(|t| t.capability == capability)
            .map_or(&[], |t| t.items.as_slice())
    }

    fn names(items: &[PlacedItem]) -> Vec<(&str, &str)> {
        items
            .iter()
            .map(|i| (i.object.kind.as_str(), i.object.name.as_str()))
            .collect()
    }

    #[test]
    fn a_mariadb_backup_that_names_its_database_in_a_field_is_on_its_backups_tab() {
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

        let db = root(&placement, "MariaDB", "db");
        assert_eq!(db.role, RootRole::Database);
        let backups = tab(db, Capability::Backups);
        assert_eq!(names(backups), [("Backup", "nightly-once")]);
        assert_eq!(backups[0].rule, PlacementRule::Declared);
        assert_eq!(placement.other, []);
    }

    #[test]
    fn a_scaled_object_is_on_the_scaling_tab_of_the_deployment_it_targets() {
        let mut snapshot = snapshot(vec![deployment("web")]);
        snapshot.declared.push(declared(
            "keda.sh/v1alpha1",
            "ScaledObject",
            meta("web", 1, None),
            &json!({"scaleTargetRef": {"name": "web"}}),
            &json!([]),
        ));

        let placement = place(&snapshot, &declarations());

        let web = root(&placement, "Deployment", "web");
        assert_eq!(web.role, RootRole::Service);
        assert_eq!(
            names(tab(web, Capability::Scaling)),
            [("ScaledObject", "web")]
        );
    }

    #[test]
    fn a_k8up_schedule_is_on_each_volume_it_selects_and_its_runs_are_its_backups() {
        let schedule = ("k8up.io/v1", "Schedule", "daily");
        let mut snapshot = snapshot(vec![
            claim("data", json!({"k8up.io/backup": "true"})),
            claim("uploads", json!({"k8up.io/backup": "true"})),
            claim("cache", json!({})),
            job(
                "backup-daily-1",
                11,
                ("k8up.io/v1", "Backup", "daily-1"),
                true,
            ),
            job(
                "backup-daily-2",
                12,
                ("k8up.io/v1", "Backup", "daily-2"),
                false,
            ),
        ]);
        snapshot.declared.push(declared(
            "k8up.io/v1",
            "Schedule",
            meta("daily", 0, None),
            &json!({"backup": {}}),
            &json!([]),
        ));
        for (name, minute) in [("daily-1", 1), ("daily-2", 2)] {
            snapshot.declared.push(declared(
                "k8up.io/v1",
                "Backup",
                meta(name, minute, Some(schedule)),
                &json!({}),
                &json!([]),
            ));
        }

        let placement = place(&snapshot, &declarations());

        for volume in ["data", "uploads"] {
            let volume = root(&placement, "PersistentVolumeClaim", volume);
            assert_eq!(volume.role, RootRole::Volume);
            let backups = tab(volume, Capability::Backups);
            assert_eq!(names(backups), [("Schedule", "daily")]);
            let runs: Vec<(&LocalObjectRef, bool)> = backups[0]
                .runs
                .iter()
                .map(|run| (&run.object, run.counts))
                .collect();
            assert_eq!(
                runs,
                [
                    (&LocalObjectRef::new("k8up.io", "Backup", "daily-2"), true),
                    (&LocalObjectRef::new("k8up.io", "Backup", "daily-1"), false),
                ]
            );
            // The old run failed, the newest one did not.
            assert_eq!(volume.health, Health::Ok);
        }
        let cache = root(&placement, "PersistentVolumeClaim", "cache");
        assert_eq!(tab(cache, Capability::Backups), []);
        assert!(
            !placement
                .roots
                .iter()
                .any(|r| r.object.kind == "Job" || r.object.kind == "Schedule")
        );
    }

    /// A database with a scheduled backup whose last run failed, and two manual backups that
    /// failed earlier.
    fn failing_database(newer_manual: Option<bool>) -> Snapshot {
        let mut snapshot = snapshot(vec![
            json!({"apiVersion": "batch/v1", "kind": "CronJob",
                   "metadata": meta("nightly", 0, Some(("k8s.mariadb.com/v1alpha1", "Backup", "nightly"))),
                   "spec": {"schedule": "0 3 * * *", "jobTemplate": {"spec": {"template": {"spec": {
                       "containers": [{"name": "backup", "image": "mariadb"}]}}}}}}),
            job("nightly-1", 20, ("batch/v1", "CronJob", "nightly"), false),
            job("nightly-2", 30, ("batch/v1", "CronJob", "nightly"), true),
            job(
                "manual-1",
                1,
                ("k8s.mariadb.com/v1alpha1", "Backup", "manual-1"),
                true,
            ),
            job(
                "manual-2",
                2,
                ("k8s.mariadb.com/v1alpha1", "Backup", "manual-2"),
                true,
            ),
        ]);
        snapshot.owners.push(mariadb("db"));
        let reference = json!({"name": "db"});
        snapshot.declared.push(declared(
            "k8s.mariadb.com/v1alpha1",
            "Backup",
            meta("nightly", 0, None),
            &json!({"mariaDbRef": reference, "schedule": {"cron": "0 3 * * *"}}),
            &json!([{"type": "Complete", "status": "False", "reason": "CronJobFailed"}]),
        ));
        let mut manual = vec![("manual-1", 1, true), ("manual-2", 2, true)];
        if let Some(failed) = newer_manual {
            manual.push(("manual-3", 40, failed));
            snapshot
                .insert(job(
                    "manual-3",
                    40,
                    ("k8s.mariadb.com/v1alpha1", "Backup", "manual-3"),
                    failed,
                ))
                .unwrap();
        }
        for (name, minute, failed) in manual {
            let reason = if failed { "JobFailed" } else { "JobComplete" };
            snapshot.declared.push(declared(
                "k8s.mariadb.com/v1alpha1",
                "Backup",
                meta(name, minute, None),
                &json!({"mariaDbRef": reference}),
                &json!([{"type": "Complete", "status": "True", "reason": reason}]),
            ));
        }
        snapshot
    }

    #[test]
    fn only_the_newest_run_of_a_schedule_and_of_the_manual_backups_counts() {
        let placement = place(&failing_database(None), &declarations());

        let db = root(&placement, "MariaDB", "db");
        assert_eq!(db.health, Health::Fail);
        let backups = tab(db, Capability::Backups);
        let counting: Vec<(&str, bool, bool)> = backups
            .iter()
            .map(|i| (i.object.name.as_str(), i.run, i.counts))
            .collect();
        assert_eq!(
            counting,
            [
                ("manual-1", true, false),
                ("manual-2", true, true),
                ("nightly", false, true),
            ]
        );
        let nightly = backups.iter().find(|i| i.object.name == "nightly").unwrap();
        assert_eq!(nightly.runs[0].object.name, "nightly-2");
        assert_eq!(
            nightly.runs[0].readiness.map(|r| r.status),
            Some(Status::Failed)
        );
        assert!(!nightly.runs[1].counts);
    }

    #[test]
    fn a_scheduled_backup_its_database_controls_is_on_the_backups_tab_and_counts_to_its_state() {
        let mut snapshot = snapshot(vec![
            json!({"apiVersion": "batch/v1", "kind": "CronJob",
                   "metadata": meta("nightly", 0, Some(("k8s.mariadb.com/v1alpha1", "Backup", "nightly"))),
                   "spec": {"schedule": "0 3 * * *", "jobTemplate": {"spec": {"template": {"spec": {
                       "containers": [{"name": "backup", "image": "mariadb"}]}}}}}}),
            job("nightly-1", 20, ("batch/v1", "CronJob", "nightly"), false),
        ]);
        snapshot.owners.push(mariadb("db"));
        snapshot.declared.push(declared(
            "k8s.mariadb.com/v1alpha1",
            "Backup",
            meta(
                "nightly",
                1,
                Some(("k8s.mariadb.com/v1alpha1", "MariaDB", "db")),
            ),
            &json!({"schedule": {"cron": "0 3 * * *"}}),
            &json!([{"type": "Stalled", "status": "True"}]),
        ));

        let placement = place(&snapshot, &declarations());

        let db = root(&placement, "MariaDB", "db");
        let backups = tab(db, Capability::Backups);
        assert_eq!(names(backups), [("Backup", "nightly")]);
        assert_eq!(backups[0].rule, PlacementRule::Owner);
        assert_eq!(backups[0].runs.len(), 1);
        assert_eq!(tab(db, Capability::Runs), []);
        assert_eq!(db.health, Health::Fail);
        assert_eq!(placement.other, []);
    }

    #[test]
    fn old_failed_manual_backups_do_not_keep_a_database_red_once_a_newer_one_succeeds() {
        let mut snapshot = failing_database(Some(false));
        // The schedule's last run succeeded too.
        snapshot
            .jobs
            .retain(|job| job.metadata.name.as_deref() != Some("nightly-2"));

        let placement = place(&snapshot, &declarations());

        assert_eq!(root(&placement, "MariaDB", "db").health, Health::Ok);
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
        let worker = root(&placement, "Deployment", "worker");
        assert_eq!(
            names(tab(worker, Capability::Scaling)),
            [("ScaledObject", "worker")]
        );
    }

    #[test]
    fn a_failing_object_in_other_resources_turns_no_root_red() {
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
        assert_eq!(root(&placement, "Deployment", "web").health, Health::Idle);
    }

    #[test]
    fn an_ingress_hpa_and_env_source_are_on_their_workload_s_tabs() {
        let mut web = deployment("web");
        web["spec"]["template"]["spec"]["containers"][0]["envFrom"] =
            json!([{"configMapRef": {"name": "web-env"}}]);
        let snapshot = snapshot(vec![
            web,
            json!({"apiVersion": "v1", "kind": "ConfigMap", "metadata": meta("web-env", 0, None)}),
            json!({"apiVersion": "v1", "kind": "Service", "metadata": meta("web", 0, None),
                   "spec": {"selector": {"app": "web"}, "ports": [{"port": 80}]}}),
            json!({"apiVersion": "networking.k8s.io/v1", "kind": "Ingress", "metadata": meta("web", 0, None),
                   "spec": {"rules": [{"host": "shop.example.com", "http": {"paths": [{
                       "path": "/", "pathType": "Prefix",
                       "backend": {"service": {"name": "web", "port": {"number": 80}}}}]}}]}}),
            json!({"apiVersion": "autoscaling/v2", "kind": "HorizontalPodAutoscaler",
                   "metadata": meta("web", 0, None),
                   "spec": {"scaleTargetRef": {"apiVersion": "apps/v1", "kind": "Deployment", "name": "web"},
                            "maxReplicas": 3}}),
        ]);

        let placement = place(&snapshot, &declarations());

        let web = root(&placement, "Deployment", "web");
        assert_eq!(names(tab(web, Capability::Domains)), [("Ingress", "web")]);
        assert_eq!(
            names(tab(web, Capability::Scaling)),
            [("HorizontalPodAutoscaler", "web")]
        );
        assert_eq!(
            names(tab(web, Capability::Variables)),
            [("ConfigMap", "web-env")]
        );
        assert!(
            tab(web, Capability::Domains)
                .iter()
                .all(|i| i.rule == PlacementRule::Core)
        );
    }

    #[test]
    fn a_secret_a_database_owns_is_on_the_variables_tab_of_the_app_that_reads_it() {
        let mut web = deployment("web");
        web["spec"]["template"]["spec"]["containers"][0]["envFrom"] =
            json!([{"secretRef": {"name": "db-app"}}]);
        let mut snapshot = snapshot(vec![
            web,
            json!({"apiVersion": "v1", "kind": "Secret",
                   "metadata": meta("db-app", 0, Some(("k8s.mariadb.com/v1alpha1", "MariaDB", "db")))}),
        ]);
        snapshot.owners.push(mariadb("db"));

        let placement = place(&snapshot, &declarations());

        let web = root(&placement, "Deployment", "web");
        assert_eq!(
            names(tab(web, Capability::Variables)),
            [("Secret", "db-app")]
        );
        assert_eq!(tab(web, Capability::Variables)[0].rule, PlacementRule::Core);
        assert_eq!(
            tab(root(&placement, "MariaDB", "db"), Capability::Variables),
            []
        );
    }

    #[test]
    fn the_autoscaler_a_scaled_object_owns_is_not_listed_beside_it() {
        let mut snapshot = snapshot(vec![
            deployment("web"),
            json!({"apiVersion": "autoscaling/v2", "kind": "HorizontalPodAutoscaler",
                   "metadata": meta("keda-hpa-web", 1, Some(("keda.sh/v1alpha1", "ScaledObject", "web"))),
                   "spec": {"scaleTargetRef": {"apiVersion": "apps/v1", "kind": "Deployment", "name": "web"},
                            "maxReplicas": 3}}),
        ]);
        snapshot.declared.push(declared(
            "keda.sh/v1alpha1",
            "ScaledObject",
            meta("web", 1, None),
            &json!({"scaleTargetRef": {"name": "web"}}),
            &json!([]),
        ));

        let placement = place(&snapshot, &declarations());

        let web = root(&placement, "Deployment", "web");
        assert_eq!(
            names(tab(web, Capability::Scaling)),
            [("ScaledObject", "web")]
        );
    }

    #[test]
    fn an_external_secret_that_writes_a_secret_a_service_reads_is_on_the_service_s_variables_tab() {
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
        let web = root(&placement, "Deployment", "web");
        assert_eq!(
            names(tab(web, Capability::Variables)),
            [("ExternalSecret", "db")]
        );
    }

    #[test]
    fn a_restore_its_claim_owns_goes_with_the_claim_s_workload() {
        let mut set = json!({"apiVersion": "apps/v1", "kind": "StatefulSet",
            "metadata": meta("redis", 0, None),
            "spec": {"selector": {"matchLabels": {"app": "redis"}},
                     "template": {"metadata": {"labels": {"app": "redis"}},
                                  "spec": {"containers": [{"name": "redis", "image": "redis"}]}},
                     "volumeClaimTemplates": [{"metadata": {"name": "data"}}]}});
        set["metadata"]["uid"] = json!("uid-redis");
        let mut snapshot = snapshot(vec![set, claim("data-redis-0", json!({}))]);
        snapshot.declared.push(declared(
            "k8up.io/v1",
            "Restore",
            meta(
                "data-redis-0-restore-1",
                1,
                Some(("v1", "PersistentVolumeClaim", "data-redis-0")),
            ),
            &json!({"restoreMethod": {"folder": {"claimName": "data-redis-0"}}}),
            &json!([]),
        ));

        let placement = place(&snapshot, &declarations());

        assert_eq!(placement.other, []);
        let backups = tab(
            root(&placement, "StatefulSet", "redis"),
            Capability::Backups,
        );
        assert_eq!(names(backups), [("Restore", "data-redis-0-restore-1")]);
        assert_eq!(backups[0].rule, PlacementRule::Owner);
    }
}
