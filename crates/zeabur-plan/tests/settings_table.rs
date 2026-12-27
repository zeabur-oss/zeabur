//! A change of one setting of a workload leaves every other field of the object as it is.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use serde_json::{Value, from_value, json};
    use zeabur_graph::Snapshot;
    use zeabur_plan::json::apply_patch;
    use zeabur_plan::servers::Server;
    use zeabur_plan::{Change, Fetched, Input, PlanRequest, Reads, Write, plan};

    const ALL: &[&str] = &["Deployment", "StatefulSet", "DaemonSet", "CronJob"];
    const LONG_RUNNING: &[&str] = &["Deployment", "StatefulSet", "DaemonSet"];
    const REPLICATED: &[&str] = &["Deployment", "StatefulSet"];

    /// One change, the kinds it applies to and every field it may change. A path that starts with
    /// `pod/` is in the pod template, `c/` in its first container.
    struct Row {
        kinds: &'static [&'static str],
        change: Value,
        changes: &'static [&'static str],
    }

    fn row(kinds: &'static [&'static str], change: Value, changes: &'static [&'static str]) -> Row {
        Row {
            kinds,
            change,
            changes,
        }
    }

    /// The rows by the variant of `Change` they are for. The match is exhaustive, so a new change
    /// does not compile until it has a row here or is listed as no setting of a workload.
    macro_rules! table {
        ($($variant:pat => [$($row:expr),+ $(,)?],)+ ; $($other:pat_param)|+) => {
            fn rows() -> Vec<(fn(&Change) -> bool, Row)> {
                vec![$($({
                    let is: fn(&Change) -> bool = |change| matches!(change, $variant);
                    (is, $row)
                }),+),+]
            }

            const _: fn(&Change) = |change| match change {
                $($variant)|+ => (),
                $($other)|+ => (),
            };
        };
    }

    table! {
        Change::Env { .. } => [row(
            ALL,
            json!({"op": "env", "changes": [{"op": "set", "name": "MODE", "value": "b"}]}),
            &["c/env/0/value"],
        )],
        Change::EnvImport(_) => [row(
            ALL,
            json!({"op": "envImport", "kind": "ConfigMap", "name": "more"}),
            &["c/envFrom/1"],
        )],
        Change::Image { .. } => [row(
            ALL,
            json!({"op": "image", "image": "example/web:2"}),
            &["c/image"],
        )],
        Change::Resources { .. } => [row(
            ALL,
            json!({"op": "resources", "limits": {"memory": "512Mi"}}),
            &["c/resources/limits/memory"],
        )],
        Change::Probe { .. } => [row(
            ALL,
            json!({"op": "probe", "probe": "readiness", "set": {"periodSeconds": 20}}),
            &["c/readinessProbe/periodSeconds"],
        )],
        Change::StartCommand { .. } => [row(
            ALL,
            json!({"op": "startCommand", "set": {"type": "shell", "line": "exec /web"}}),
            &["c/command/0", "c/command/1", "c/command/2", "c/args"],
        )],
        Change::Port { .. } => [row(
            ALL,
            json!({"op": "port", "from": 8443, "to": 8444}),
            &[
                "c/ports/0/containerPort",
                "c/env/1/value",
                // The probe names the port; the plan writes its number.
                "c/readinessProbe/httpGet/port",
            ],
        )],
        Change::EditMount { .. } => [row(
            ALL,
            json!({"op": "editMount", "mountPath": "/data", "readOnly": true}),
            &["c/volumeMounts/0/readOnly"],
        )],
        Change::AddVolume { .. } => [row(
            &["Deployment", "DaemonSet", "CronJob"],
            json!({"op": "addVolume", "volume": {"name": "more", "mountPath": "/more", "size": "1Gi"}}),
            &["c/volumeMounts/1", "pod/spec/volumes/1"],
        )],
        Change::RemoveVolume { .. } => [row(
            ALL,
            json!({"op": "removeVolume", "mountPath": "/data"}),
            &["c/volumeMounts/0", "pod/spec/volumes/0"],
        )],
        Change::SwapClaim { .. } => [
            row(
                &["Deployment"],
                json!({"op": "swapClaim", "from": "data", "to": "restored"}),
                &[
                    "pod/spec/volumes/0/persistentVolumeClaim/claimName",
                    "spec/strategy/type",
                    "spec/strategy/rollingUpdate",
                ],
            ),
            row(
                &["StatefulSet", "DaemonSet", "CronJob"],
                json!({"op": "swapClaim", "from": "data", "to": "restored"}),
                &["pod/spec/volumes/0/persistentVolumeClaim/claimName"],
            ),
        ],
        Change::Restart { .. } => [row(
            LONG_RUNNING,
            json!({"op": "restart"}),
            &["pod/metadata/annotations/kubectl.kubernetes.io~1restartedAt"],
        )],
        Change::Scale { .. } => [row(
            REPLICATED,
            json!({"op": "scale", "replicas": 5}),
            &["spec/replicas"],
        )],
        Change::Group { .. } => [row(
            ALL,
            json!({"op": "group", "group": "back"}),
            &["metadata/labels/zeabur.com~1group"],
        )],
        Change::SetServiceDisplayName { .. } => [row(
            ALL,
            json!({"op": "setServiceDisplayName", "displayName": "Shop"}),
            &["metadata/annotations/zeabur.com~1display-name"],
        )],
        Change::ConfigReload { .. } => [row(
            LONG_RUNNING,
            json!({"op": "configReload", "enabled": true}),
            &["metadata/annotations/reloader.stakater.com~1auto"],
        )],
        Change::AutoUpdate { .. } => [row(
            LONG_RUNNING,
            json!({"op": "autoUpdate", "update": {"type": "image", "policy": "patch"}}),
            &[
                "metadata/annotations/keel.sh~1policy",
                "metadata/annotations/keel.sh~1pollSchedule",
                "metadata/annotations/keel.sh~1trigger",
            ],
        )],
        Change::SecurityProfile { .. } => [row(
            ALL,
            json!({"op": "securityProfile", "profile": "restricted"}),
            &[
                "c/securityContext/allowPrivilegeEscalation",
                "c/securityContext/capabilities/drop",
                "pod/spec/containers/1/securityContext",
                "pod/spec/initContainers/0/securityContext",
                "pod/spec/securityContext/runAsNonRoot",
                "pod/spec/securityContext/seccompProfile",
            ],
        )],
        Change::Servers(_) => [row(
            &["Deployment", "StatefulSet", "CronJob"],
            json!({"op": "servers", "choice": {
                "type": "labels", "labels": {"disk": "ssd"}, "otherwise": "wait"
            }}),
            &["pod/spec/affinity"],
        )],
        Change::EditTask { .. } => [row(
            &["CronJob"],
            json!({"op": "editTask", "cronJob": "web", "schedule": "5 4 * * *"}),
            &["spec/schedule"],
        )],
        ;
        // Settings of other objects: routes, data, claims, the Namespace and `Build`s.
        Change::Data { .. }
        | Change::RenameDomain { .. }
        | Change::Redirect(_)
        | Change::BasicAuth(_)
        | Change::IpAllow(_)
        | Change::EgressLimit(_)
        | Change::ErrorPageHtml(_)
        | Change::ErrorPages(_)
        | Change::Maintenance(_)
        | Change::Certificate(_)
        | Change::PublicPort(_)
        | Change::ExpandVolume { .. }
        | Change::LabelVolume(_)
        | Change::SetRootDisplayName { .. }
        | Change::Details { .. }
        | Change::BuildLimits { .. }
        | Change::BuildOptions(_)
        | Change::SetBuild(_)
        | Change::ChooseBuild { .. }
        | Change::RemoveBuild { .. }
        // Creates, deletes, actions, and changes that replace what they name as a whole.
        | Change::KeepFile { .. }
        | Change::StopKeepingFile { .. }
        | Change::AddDomain(_)
        | Change::RemoveDomain { .. }
        | Change::PageServer(_)
        | Change::Template(_)
        | Change::UpgradeTemplate(_)
        | Change::RestartRoot { .. }
        | Change::Rollback { .. }
        | Change::Rebuild { .. }
        | Change::UploadToken { .. }
        | Change::ArchiveDigest { .. }
        | Change::Edit { .. }
        | Change::Create { .. }
        | Change::CreateBuiltService(_)
        | Change::CreateImageService(_)
        | Change::Compose(_)
        | Change::CreateObjectStorage(_)
        | Change::CopyS3Keys(_)
        | Change::Delete { .. }
        | Change::Adopt
        | Change::Unadopt
        | Change::DeleteProject
        | Change::ForceDeleteProject
        | Change::CreateProject { .. }
        | Change::WarnRestricted
        | Change::SkipSuggestion { .. }
        | Change::ScheduleTask { .. }
        | Change::RunTask { .. }
        | Change::DebugContainer { .. }
        | Change::ClusterTools
    }

    /// The pod template, with what the changes read or could overwrite set to values that are not
    /// the defaults.
    fn template() -> Value {
        json!({
            "metadata": {"labels": {"app": "web"}, "annotations": {"example.com/note": "kept"}},
            "spec": {
                "serviceAccountName": "web", "terminationGracePeriodSeconds": 90,
                "priorityClassName": "high", "hostAliases": [{"ip": "10.0.0.9", "hostnames": ["db"]}],
                "securityContext": {"fsGroup": 2000, "supplementalGroups": [3000]},
                "volumes": [{"name": "data", "persistentVolumeClaim": {"claimName": "data"}}],
                "initContainers": [{"name": "init", "image": "example/init:1"}],
                "containers": [{
                    "name": "web", "image": "example/web:1",
                    "command": ["/web"], "args": ["--listen", "8443"], "workingDir": "/srv",
                    "imagePullPolicy": "Always",
                    "ports": [
                        {"name": "https", "containerPort": 8443, "protocol": "TCP"},
                        {"containerPort": 9000}
                    ],
                    "env": [{"name": "MODE", "value": "a"}, {"name": "PORT", "value": "8443"}],
                    "envFrom": [{"prefix": "X_", "configMapRef": {"name": "base", "optional": true}}],
                    "volumeMounts": [{"name": "data", "mountPath": "/data", "subPath": "files"}],
                    "readinessProbe": {
                        "httpGet": {
                            "path": "/healthz", "port": "https", "scheme": "HTTPS",
                            "httpHeaders": [{"name": "X-Check", "value": "zeabur"}]
                        },
                        "initialDelaySeconds": 60, "periodSeconds": 15, "timeoutSeconds": 5,
                        "successThreshold": 2, "failureThreshold": 4
                    },
                    "resources": {
                        "requests": {"cpu": "100m", "memory": "128Mi", "nvidia.com/gpu": "1"},
                        "limits": {"cpu": "1", "memory": "256Mi", "ephemeral-storage": "2Gi"},
                        "claims": [{"name": "device"}]
                    },
                    "securityContext": {"runAsUser": 1234, "capabilities": {"add": ["NET_BIND_SERVICE"]}},
                    "lifecycle": {"preStop": {"exec": {"command": ["sleep", "5"]}}}
                }, {"name": "side", "image": "example/side:1"}]
            }
        })
    }

    /// The object of `kind` named `web`.
    fn object(kind: &str) -> Value {
        let selector = json!({"matchLabels": {"app": "web"}});
        let spec = match kind {
            "Deployment" => json!({
                "replicas": 3, "selector": selector, "template": template(),
                "minReadySeconds": 7, "revisionHistoryLimit": 4, "progressDeadlineSeconds": 90,
                "strategy": {"type": "RollingUpdate", "rollingUpdate": {"maxSurge": 2}}
            }),
            "StatefulSet" => json!({
                "replicas": 3, "selector": selector, "template": template(),
                "serviceName": "web", "podManagementPolicy": "Parallel", "minReadySeconds": 7,
                "updateStrategy": {"type": "OnDelete"}
            }),
            "DaemonSet" => json!({
                "selector": selector, "template": template(), "minReadySeconds": 7,
                "updateStrategy": {"type": "OnDelete"}
            }),
            _ => {
                let mut pod = template();
                pod["spec"]["restartPolicy"] = json!("OnFailure");
                json!({
                    "schedule": "0 3 * * *", "timeZone": "Asia/Taipei",
                    "concurrencyPolicy": "Replace", "suspend": true,
                    "startingDeadlineSeconds": 120, "successfulJobsHistoryLimit": 7,
                    "failedJobsHistoryLimit": 5,
                    "jobTemplate": {"spec": {"backoffLimit": 2, "template": pod}}
                })
            }
        };
        let version = if kind == "CronJob" {
            "batch/v1"
        } else {
            "apps/v1"
        };
        json!({
            "apiVersion": version, "kind": kind,
            "metadata": {
                "name": "web", "namespace": "shop", "resourceVersion": "3", "uid": "u1",
                "labels": {"app": "web", "team": "shop"},
                "annotations": {"example.com/owner": "shop"}
            },
            "spec": spec
        })
    }

    fn snapshot(kind: &str) -> Snapshot {
        let claim = |name: &str| {
            from_value(json!({"metadata": {"name": name, "namespace": "shop"}})).unwrap()
        };
        let mut snapshot = Snapshot {
            namespace: "shop".to_owned(),
            persistent_volume_claims: vec![claim("data"), claim("restored")],
            config_maps: vec![
                from_value(json!({"metadata": {"name": "more", "namespace": "shop"}})).unwrap(),
            ],
            ..Snapshot::default()
        };
        let object = object(kind);
        match kind {
            "Deployment" => snapshot.deployments.push(from_value(object).unwrap()),
            "StatefulSet" => snapshot.stateful_sets.push(from_value(object).unwrap()),
            "DaemonSet" => snapshot.daemon_sets.push(from_value(object).unwrap()),
            _ => snapshot.cron_jobs.push(from_value(object).unwrap()),
        }
        snapshot
    }

    /// The request for `change` of the object of `kind`.
    fn requested(kind: &str, change: &Value) -> PlanRequest {
        let mut change = change.clone();
        if change["op"] == "servers" {
            let resource = format!("{}s", kind.to_lowercase());
            let group = if kind == "CronJob" { "batch" } else { "apps" };
            change["resource"] = json!({"group": group, "version": "v1", "resource": resource});
            change["name"] = json!("web");
        } else if change["op"] != "editTask" {
            change["workload"] = json!({"kind": kind, "name": "web"});
            change["container"] = json!("web");
        }
        from_value(json!({"changes": [change]})).unwrap()
    }

    /// The JSON pointers of the fields that differ between `before` and `after`.
    fn differences(
        at: &str,
        before: Option<&Value>,
        after: Option<&Value>,
        found: &mut BTreeSet<String>,
    ) {
        let escape = |key: &str| key.replace('~', "~0").replace('/', "~1");
        match (before, after) {
            (Some(Value::Object(a)), Some(Value::Object(b))) => {
                for key in a.keys().chain(b.keys()) {
                    let at = format!("{at}/{}", escape(key));
                    differences(&at, a.get(key), b.get(key), found);
                }
            }
            (Some(Value::Array(a)), Some(Value::Array(b))) => {
                for i in 0..a.len().max(b.len()) {
                    differences(&format!("{at}/{i}"), a.get(i), b.get(i), found);
                }
            }
            _ if before != after => {
                found.insert(at.to_owned());
            }
            _ => {}
        }
    }

    /// The pointer of a path of a [`Row`] in the object of `kind`.
    fn full(kind: &str, path: &str) -> String {
        let pod = if kind == "CronJob" {
            "/spec/jobTemplate/spec/template"
        } else {
            "/spec/template"
        };
        [
            ("c/", format!("{pod}/spec/containers/0/")),
            ("pod/", format!("{pod}/")),
        ]
        .iter()
        .find_map(|(short, long)| Some(format!("{long}{}", path.strip_prefix(short)?)))
        .unwrap_or_else(|| format!("/{path}"))
    }

    /// The fields of the object of `kind` that the planned write of `change` changes.
    fn changed(kind: &str, change: &Value) -> Result<BTreeSet<String>, String> {
        let snapshot = snapshot(kind);
        let servers = [Server {
            name: "one".to_owned(),
            labels: BTreeMap::from([("disk".to_owned(), "ssd".to_owned())]),
            taints: Vec::new(),
        }];
        let mut input = Input::new(&snapshot, "2026-10-23T00:00:00Z");
        input.cluster.reloader = Some(true);
        input.cluster.servers = Some(&servers);
        let request = requested(kind, change);
        // A choice of servers reads its object apart from the snapshot.
        let fetched: Vec<Fetched> = if let Change::Servers(servers) = &request.changes[0] {
            vec![Fetched {
                resource: servers.resource.clone(),
                name: servers.name.clone(),
                object: object(kind),
            }]
        } else {
            Vec::new()
        };
        let reads = Reads {
            objects: &fetched,
            ..Reads::default()
        };
        input.reads = &reads;
        let plan = plan(input, &request).map_err(|e| format!("{}: {}", e.code, e.detail))?;
        let operations = plan
            .objects
            .iter()
            .filter(|o| o.target.kind == kind)
            .find_map(|o| {
                if let Write::Patch { operations, .. } = &o.write {
                    Some(operations)
                } else {
                    None
                }
            })
            .ok_or("the workload is not patched")?;
        let before = object(kind);
        let after = apply_patch(&before, operations).map_err(|e| format!("{e:?}"))?;
        let mut found = BTreeSet::new();
        differences("", Some(&before), Some(&after), &mut found);
        Ok(found)
    }

    #[test]
    fn adding_a_display_name_checks_the_reviewed_metadata() {
        for empty in [false, true] {
            let mut snapshot = snapshot("StatefulSet");
            let meta = &mut snapshot.stateful_sets[0].metadata;
            meta.generation = Some(1);
            if empty {
                meta.annotations = None;
            }
            let request = requested(
                "StatefulSet",
                &json!({"op": "setServiceDisplayName", "displayName": "Shop"}),
            );
            let planned = plan(Input::new(&snapshot, "now"), &request).unwrap();
            let Write::Patch { operations, .. } = &planned.objects[0].write else {
                panic!("expected a patch")
            };
            let mut live = serde_json::to_value(&snapshot.stateful_sets[0]).unwrap();
            apply_patch(&live, operations).unwrap();
            live["metadata"]["resourceVersion"] = json!("4");
            let key = if empty {
                "example.com/note"
            } else {
                "zeabur.com/display-name"
            };
            live["metadata"]["annotations"][key] = json!("Store");
            assert!(apply_patch(&live, operations).is_err());
        }
    }

    #[test]
    fn updates_use_the_final_images() {
        let pinned = format!("example/web@sha256:{}", "a".repeat(64));
        for (before, after, allowed) in [
            ("example/web:1", pinned.as_str(), false),
            (pinned.as_str(), "example/web:2", true),
        ] {
            let mut snapshot = snapshot("Deployment");
            snapshot.deployments[0]
                .spec
                .as_mut()
                .unwrap()
                .template
                .spec
                .as_mut()
                .unwrap()
                .containers[0]
                .image = Some(before.to_owned());
            let mut request = requested(
                "Deployment",
                &json!({"op": "autoUpdate", "update": {"type": "image", "policy": "patch"}}),
            );
            request
                .changes
                .extend(requested("Deployment", &json!({"op": "image", "image": after})).changes);
            for _ in 0..2 {
                let result = plan(Input::new(&snapshot, "now"), &request);
                if allowed {
                    result.unwrap();
                } else {
                    assert_eq!(result.unwrap_err().code, "policy_not_allowed");
                }
                request.changes.reverse();
            }
        }
    }

    #[test]
    fn a_change_of_one_setting_leaves_the_other_fields_as_they_are() {
        let mut wrong = Vec::new();
        for (is_its_variant, row) in rows() {
            for kind in row.kinds {
                let change = &row.change;
                assert!(
                    is_its_variant(&requested(kind, change).changes[0]),
                    "{change}"
                );
                let expected: BTreeSet<String> =
                    row.changes.iter().map(|p| full(kind, p)).collect();
                let found = changed(kind, change);
                if found.as_ref() != Ok(&expected) {
                    wrong.push(format!("{kind} {}: {found:?}", change["op"]));
                }
            }
        }
        assert_eq!(wrong, Vec::<String>::new(), "{}", wrong.join("\n"));
    }
}
