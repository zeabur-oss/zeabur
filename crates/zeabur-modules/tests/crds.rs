//! The kinds of other products that Zeabur reads and writes against the CRDs of the chart release
//! the catalogue installs (`fixtures/crds`): each field Zeabur declares is in the CRD, with its
//! type and enum values.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod tests {
    use std::path::Path;

    use kube::CustomResourceExt;
    use serde_json::{Value, json};
    use zeabur_builder_api::build::Build;
    use zeabur_builder_api::build_run::BuildRun;
    use zeabur_builder_api::cluster_builder::ClusterBuilder;
    use zeabur_modules::{
        alertmanager, blackbox_exporter, cert_manager, cloudnative_pg, dragonfly, falco, k8up,
        keda, longhorn, mariadb_operator, moco, mongodb_kubernetes, percona_mongodb, seaweedfs,
        system_upgrade_controller, trivy_operator, velero, vertical_pod_autoscaler,
    };

    #[test]
    fn the_k8up_kinds_are_in_its_crds() {
        aligned::<k8up::crd::Schedule>("k8up");
        aligned::<k8up::crd::Backup>("k8up");
        aligned::<k8up::crd::PodConfig>("k8up");
        aligned::<k8up::crd::Restore>("k8up");
        aligned::<k8up::crd::Snapshot>("k8up");
    }

    #[test]
    fn the_scaled_object_is_in_its_crd() {
        aligned::<keda::crd::ScaledObject>("keda");
    }

    #[test]
    fn the_longhorn_kinds_are_in_its_crds() {
        aligned::<longhorn::crd::Volume>("longhorn");
        aligned::<longhorn::crd::Replica>("longhorn");
    }

    #[test]
    fn the_seaweedfs_kinds_are_in_its_crds() {
        aligned::<seaweedfs::crd::Seaweed>("seaweedfs-operator");
        aligned::<seaweedfs::crd::Bucket>("seaweedfs-operator");
        aligned::<seaweedfs::crd::S3Credentials>("seaweedfs-operator");
        aligned::<seaweedfs::crd::S3Identity>("seaweedfs-operator");
        aligned::<seaweedfs::crd::S3Policy>("seaweedfs-operator");
        aligned::<seaweedfs::crd::S3PolicyBinding>("seaweedfs-operator");
    }

    #[test]
    fn the_velero_kinds_are_in_its_crds() {
        aligned::<velero::crd::Backup>("velero");
        aligned::<velero::crd::Schedule>("velero");
        aligned::<velero::crd::BackupStorageLocation>("velero");
        aligned::<velero::crd::PodVolumeBackup>("velero");
        aligned::<velero::crd::Restore>("velero");
        aligned::<velero::crd::DownloadRequest>("velero");
    }

    #[test]
    fn the_percona_mongodb_kinds_are_in_its_crds() {
        aligned::<percona_mongodb::crd::PerconaServerMongoDB>("percona-mongodb");
        aligned::<percona_mongodb::crd::PerconaServerMongoDBBackup>("percona-mongodb");
        aligned::<percona_mongodb::crd::PerconaServerMongoDBRestore>("percona-mongodb");
    }

    #[test]
    fn the_cloudnative_pg_kinds_are_in_its_crds() {
        aligned::<cloudnative_pg::crd::Cluster>("cloudnative-pg");
        aligned::<cloudnative_pg::crd::ScheduledBackup>("cloudnative-pg");
        aligned::<cloudnative_pg::crd::Backup>("cloudnative-pg");
        aligned::<cloudnative_pg::crd::ClusterImageCatalog>("cloudnative-pg");
        aligned::<cloudnative_pg::crd::ObjectStore>("cloudnative-pg");
    }

    #[test]
    fn the_dragonfly_kind_is_in_its_crd() {
        aligned::<dragonfly::crd::Dragonfly>("dragonfly-operator");
    }

    #[test]
    fn the_mariadb_operator_kinds_are_in_its_crds() {
        aligned::<mariadb_operator::crd::MariaDB>("mariadb-operator");
        aligned::<mariadb_operator::crd::Backup>("mariadb-operator");
        aligned::<mariadb_operator::crd::SqlJob>("mariadb-operator");
    }

    #[test]
    fn the_moco_kinds_are_in_its_crds() {
        aligned::<moco::crd::MySQLCluster>("moco");
        aligned::<moco::crd::BackupPolicy>("moco");
    }

    #[test]
    fn the_mongodb_community_kind_is_in_its_crd() {
        aligned::<mongodb_kubernetes::crd::MongoDBCommunity>("mongodb-kubernetes");
    }

    #[test]
    fn the_vertical_pod_autoscaler_kind_is_in_its_crd() {
        aligned::<vertical_pod_autoscaler::crd::VerticalPodAutoscaler>("vertical-pod-autoscaler");
    }

    #[test]
    fn the_system_upgrade_controller_plan_is_in_its_crd() {
        aligned::<system_upgrade_controller::crd::Plan>("system-upgrade-controller");
    }

    #[test]
    fn the_falco_reports_are_in_the_policy_report_crds() {
        let ours = schema_of::<falco::crd::Report>();
        for name in [
            "policyreports.wgpolicyk8s.io",
            "clusterpolicyreports.wgpolicyk8s.io",
        ] {
            aligned_to("falco", name, "v1alpha2", &ours);
        }
    }

    #[test]
    fn the_scan_reports_are_in_their_crds() {
        aligned_to(
            "trivy-operator",
            "vulnerabilityreports.aquasecurity.github.io",
            "v1alpha1",
            &schema_of::<trivy_operator::crd::VulnerabilityReport>(),
        );
        aligned_to(
            "trivy-operator",
            "exposedsecretreports.aquasecurity.github.io",
            "v1alpha1",
            &schema_of::<trivy_operator::crd::ExposedSecretReport>(),
        );
    }

    /// The chart installs the CRD with an open `spec`, so only the status is checked against it.
    #[test]
    fn the_alertmanager_config_status_is_in_its_crd() {
        let ours = json!({"type": "object", "properties": {
            "spec": schema_of::<alertmanager::VmAlertmanagerConfigSpec>(),
            "status": schema_of::<alertmanager::VmAlertmanagerConfigStatus>(),
        }});
        aligned_to(
            "victoria-metrics-operator",
            "vmalertmanagerconfigs.operator.victoriametrics.com",
            "v1beta1",
            &ours,
        );
    }

    /// Its `spec` is open too.
    #[test]
    fn the_probe_status_is_in_its_crd() {
        let ours = json!({"type": "object", "properties": {
            "spec": schema_of::<blackbox_exporter::crd::VmProbeSpec>(),
            "status": schema_of::<blackbox_exporter::crd::VmProbeStatus>(),
        }});
        aligned_to(
            "victoria-metrics-operator",
            "vmprobes.operator.victoriametrics.com",
            "v1beta1",
            &ours,
        );
    }

    #[test]
    fn the_cluster_issuer_is_in_its_crd() {
        aligned::<cert_manager::crd::ClusterIssuer>("cert-manager");
    }

    /// `HTTPRoute` is read through its spec and status, each whole.
    #[test]
    fn the_http_route_fields_are_in_its_crd() {
        let ours = json!({"type": "object", "properties": {
            "spec": schema_of::<zeabur_model::http_route::HttpRouteSpec>(),
            "status": schema_of::<zeabur_model::http_route::HttpRouteStatus>(),
        }});
        aligned_to(
            "traefik",
            "httproutes.gateway.networking.k8s.io",
            "v1",
            &ours,
        );
    }

    #[test]
    fn the_gateway_fields_are_in_its_crd() {
        let ours = json!({"type": "object", "properties": {
            "spec": schema_of::<zeabur_model::gateway::GatewaySpec>(),
            "status": schema_of::<zeabur_model::gateway::GatewayStatus>(),
        }});
        aligned_to("traefik", "gateways.gateway.networking.k8s.io", "v1", &ours);
    }

    #[test]
    fn the_gateway_class_is_in_its_crd() {
        aligned::<zeabur_kube::gateway_class::GatewayClass>("traefik");
    }

    #[test]
    fn the_builder_kinds_are_in_its_crds() {
        aligned::<Build>("zeabur-builder");
        aligned::<BuildRun>("zeabur-builder");
        aligned::<ClusterBuilder>("zeabur-builder");
    }

    /// The schema of `T`, with its sub-schemas inline.
    fn schema_of<T: schemars::JsonSchema>() -> Value {
        let generator = schemars::generate::SchemaSettings::openapi3()
            .with(|s| s.inline_subschemas = true)
            .into_generator();
        serde_json::to_value(generator.into_root_schema_for::<T>()).unwrap()
    }

    /// Fields that Zeabur needs to read an object and that its CRD leaves optional. The chart
    /// installs `VMAlertmanagerConfig` with an open `spec`, so its route and receivers are
    /// optional there, but a channel is told apart by them.
    const NEEDED: &[(&str, &str)] = &[
        ("snapshots.k8up.io", "spec.date"),
        ("snapshots.k8up.io", "spec.id"),
        ("snapshots.k8up.io", "spec.paths"),
        ("snapshots.k8up.io", "spec.repository"),
        (
            "perconaservermongodbbackups.psmdb.percona.com",
            "spec.clusterName",
        ),
        ("backups.k8s.mariadb.com", "spec.mariaDbRef.name"),
        (
            "vmalertmanagerconfigs.operator.victoriametrics.com",
            "spec.route",
        ),
        (
            "verticalpodautoscalers.autoscaling.k8s.io",
            "spec.targetRef.apiVersion",
        ),
        (
            "verticalpodautoscalers.autoscaling.k8s.io",
            "status.recommendation.containerRecommendations[].containerName",
        ),
        (
            "vmalertmanagerconfigs.operator.victoriametrics.com",
            "spec.receivers",
        ),
        ("vmprobes.operator.victoriametrics.com", "spec.vmProberSpec"),
    ];

    /// Panics with every field of `K` that its CRD in `fixtures/crds/<component>.yaml` does not
    /// have, and every required field that the CRD does not require and that is not in `NEEDED`.
    fn aligned<K: CustomResourceExt>(component: &str) {
        let ours = K::crd();
        let version = &ours.spec.versions[0];
        let schema =
            serde_json::to_value(&version.schema.as_ref().unwrap().open_api_v3_schema).unwrap();
        aligned_to(component, K::crd_name(), &version.name, &schema);
    }

    /// Panics with every field of `ours` that version `version` of CRD `name` in
    /// `fixtures/crds/<component>.yaml` does not have, and every required field that the CRD does
    /// not require and that is not in `NEEDED`.
    fn aligned_to(component: &str, name: &str, version: &str, ours: &Value) {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/crds")
            .join(format!("{component}.yaml"));
        let crds: Vec<Value> =
            serde_saphyr::from_multiple(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let crd = crds
            .iter()
            .find(|c| c["metadata"]["name"] == name)
            .unwrap_or_else(|| panic!("{name} is not in {}", file.display()));
        let theirs = crd["spec"]["versions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == version)
            .unwrap_or_else(|| panic!("{name} has no version {version}"));
        let errors: Vec<_> = subset(ours, &theirs["schema"]["openAPIV3Schema"])
            .into_iter()
            .filter(|e| {
                !NEEDED
                    .iter()
                    .any(|(kind, field)| *kind == name && e.starts_with(field))
            })
            .collect();
        assert!(errors.is_empty(), "{name}:\n{}", errors.join("\n"));
    }

    /// Where `ours` asks for a field, a type or an enum value that `theirs` does not have.
    fn subset(ours: &Value, theirs: &Value) -> Vec<String> {
        let mut errors = Vec::new();
        walk(ours, theirs, "", &mut errors);
        errors
    }

    fn walk(ours: &Value, theirs: &Value, path: &str, errors: &mut Vec<String>) {
        let shaped = |s: &Value| {
            ["type", "properties", "items", "enum"]
                .iter()
                .any(|k| s.get(k).is_some())
                || s.get("additionalProperties").is_some_and(Value::is_object)
        };
        // A `Value` field, copied as it is: only its path counts.
        if !shaped(ours) {
            return;
        }
        let open = theirs["x-kubernetes-preserve-unknown-fields"] == true;
        if open && !shaped(theirs) {
            return;
        }
        for key in ["allOf", "anyOf", "oneOf"] {
            for alternative in ours[key].as_array().into_iter().flatten() {
                walk(alternative, theirs, path, errors);
            }
        }
        let at = if path.is_empty() { "." } else { path };
        if let (Some(a), Some(b)) = (ours["type"].as_str(), theirs["type"].as_str())
            && a != b
        {
            errors.push(format!("{at}: {a}, the CRD says {b}"));
        }
        if let Some(allowed) = theirs["enum"].as_array() {
            for value in ours["enum"].as_array().into_iter().flatten() {
                if !value.is_null() && !allowed.contains(value) {
                    errors.push(format!("{at}: {value} is not in the CRD's enum"));
                }
            }
        }
        // `spec` is required of every object: `kube` adds it, the CRD need not.
        let defaulted = |name: &str| theirs["properties"][name].get("default").is_some();
        for name in ours["required"].as_array().into_iter().flatten() {
            let required = theirs["required"]
                .as_array()
                .is_some_and(|required| required.contains(name));
            if !path.is_empty() && !required && !name.as_str().is_some_and(defaulted) {
                let field = name.as_str().unwrap_or_default();
                errors.push(format!("{at}.{field}: required here, not in the CRD"));
            }
        }
        for (name, sub) in ours["properties"].as_object().into_iter().flatten() {
            let below = if path.is_empty() {
                name.clone()
            } else {
                format!("{path}.{name}")
            };
            match theirs["properties"].get(name) {
                Some(their) => walk(sub, their, &below, errors),
                None if open => {}
                None => errors.push(format!("{below}: not in the CRD")),
            }
        }
        if let Some(items) = ours.get("items") {
            match theirs.get("items") {
                Some(their) => walk(items, their, &format!("{path}[]"), errors),
                None if open => {}
                None => errors.push(format!("{path}[]: not in the CRD")),
            }
        }
        if let Some(values) = ours.get("additionalProperties").filter(|v| v.is_object()) {
            match theirs.get("additionalProperties").filter(|v| v.is_object()) {
                Some(their) => walk(values, their, &format!("{path}{{}}"), errors),
                None if open => {}
                None => errors.push(format!("{path}{{}}: not in the CRD")),
            }
        }
    }

    fn crd() -> Value {
        json!({"type": "object", "properties": {
            "spec": {"type": "object", "properties": {
                "keepLast": {"type": "integer"},
                "selectors": {"type": "array", "items": {"type": "object", "properties": {
                    "matchLabels": {"type": "object", "additionalProperties": {"type": "string"}}
                }}},
                "pod": {"type": "object", "x-kubernetes-preserve-unknown-fields": true},
                "status": {"type": "string", "enum": ["True", "False", "Unknown"]}
            }}
        }})
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "the cases pass a `json!` literal"
    )]
    fn spec(properties: Value) -> Value {
        json!({"type": "object", "properties": {"spec": {"type": "object", "properties": properties}}})
    }

    #[test]
    fn a_field_the_crd_does_not_have_fails_with_its_path() {
        let ours = spec(
            json!({"selectors": {"type": "array", "items": {"type": "object",
            "properties": {"matchLabel": {"type": "object"}}}}}),
        );
        assert_eq!(
            subset(&ours, &crd()),
            ["spec.selectors[].matchLabel: not in the CRD"]
        );
    }

    #[test]
    fn a_type_the_crd_does_not_have_fails_with_its_path() {
        let ours = spec(json!({"keepLast": {"type": "string"},
            "selectors": {"type": "array", "items": {"type": "object", "properties": {
                "matchLabels": {"type": "object", "additionalProperties": {"type": "integer"}}}}}}));
        assert_eq!(
            subset(&ours, &crd()),
            [
                "spec.keepLast: string, the CRD says integer",
                "spec.selectors[].matchLabels{}: integer, the CRD says string",
            ]
        );
    }

    #[test]
    fn an_enum_value_the_crd_does_not_have_fails_with_its_path() {
        let ours = spec(json!({"status": {"type": "string", "enum": ["True", "Maybe", null]}}));
        assert_eq!(
            subset(&ours, &crd()),
            [r#"spec.status: "Maybe" is not in the CRD's enum"#]
        );
    }

    #[test]
    fn a_field_the_crd_does_not_require_fails_with_its_path() {
        let mut ours = spec(json!({"keepLast": {"type": "integer"}}));
        ours["properties"]["spec"]["required"] = json!(["keepLast"]);
        assert_eq!(
            subset(&ours, &crd()),
            ["spec.keepLast: required here, not in the CRD"]
        );
    }

    #[test]
    fn a_value_field_counts_by_its_path_and_an_open_object_takes_anything() {
        let ours = spec(json!({"keepLast": {}, "pod": {"type": "object",
            "properties": {"runAsUser": {"type": "integer"}}}}));
        assert_eq!(subset(&ours, &crd()), Vec::<String>::new());
        let ours = spec(json!({"keepFirst": {}}));
        assert_eq!(subset(&ours, &crd()), ["spec.keepFirst: not in the CRD"]);
    }
}
