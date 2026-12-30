//! A service from a container image is one change that makes its Deployment and the Secrets,
//! claims, Service and Ingress the form or a Compose file asks for.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use zeabur_graph::Snapshot;
    use zeabur_model::{PodSecurityLevel, starting};
    use zeabur_plan::{
        Change, ClusterInputs, EnvValueFrom, HostPort, ImageServiceChange, Input, Plan, PlanError,
        PlanRequest, PlanSettings, RegistryLogin, ServedKind, ServiceVariable, ServiceVolume,
        WaitFor, Write, plan,
    };

    fn kind(group: &str, kind: &str, plural: &str) -> ServedKind {
        ServedKind {
            group: group.to_owned(),
            kind: kind.to_owned(),
            plural: plural.to_owned(),
            namespaced: true,
        }
    }

    fn service() -> ImageServiceChange {
        ImageServiceChange {
            name: "web".to_owned(),
            image: "nginx:1.27".to_owned(),
            port: None,
            more_ports: Vec::new(),
            host: None,
            variables: Vec::new(),
            secret_variables: true,
            volumes: Vec::new(),
            replicas: 1,
            registry: None,
            pull_secret: None,
            security: PodSecurityLevel::Baseline,
            start_command: None,
            wait_for: None,
        }
    }

    fn planned(change: ImageServiceChange, issuer: Option<&str>) -> Result<Plan, PlanError> {
        let snapshot = Snapshot {
            namespace: "shop".to_owned(),
            ..Snapshot::default()
        };
        let kinds = [
            kind("", "Secret", "secrets"),
            kind("", "Service", "services"),
            kind("", "PersistentVolumeClaim", "persistentvolumeclaims"),
            kind("apps", "Deployment", "deployments"),
            kind("networking.k8s.io", "Ingress", "ingresses"),
        ];
        plan(
            Input {
                cluster: ClusterInputs {
                    kinds: &kinds,
                    ..ClusterInputs::default()
                },
                settings: PlanSettings {
                    cluster_issuer: issuer,
                    ..PlanSettings::default()
                },
                ..Input::new(&snapshot, "2026-11-20T00:00:00Z")
            },
            &PlanRequest {
                changes: vec![Change::CreateImageService(change)],
            },
        )
    }

    #[test]
    fn only_literal_ports_are_compared() {
        let mut change = service();
        change.port = Some(8080);
        change
            .variables
            .push(serde_json::from_value(json!({"name":"PORT","value":"3000"})).unwrap());
        assert_eq!(
            planned(change.clone(), None).unwrap_err().code,
            "port_mismatch"
        );
        change.variables[0] =
            serde_json::from_value(json!({"name":"PORT","value":"$(HTTP_PORT)","expands":true}))
                .unwrap();
        planned(change.clone(), None).unwrap();
        change.variables[0] = serde_json::from_value(
            json!({"name":"PORT","valueFrom":{"secretName":"web","key":"port"}}),
        )
        .unwrap();
        planned(change, None).unwrap();
    }

    fn created(plan: &Plan, kind: &str) -> Option<Value> {
        plan.objects
            .iter()
            .find(|o| o.target.kind == kind)
            .map(|o| match &o.write {
                Write::Create { body, .. } => body.clone(),
                Write::Patch { .. }
                | Write::MergePatch { .. }
                | Write::Apply { .. }
                | Write::Delete { .. }
                | Write::EphemeralContainers { .. } => panic!("{kind} is created"),
            })
    }

    fn with(edit: impl FnOnce(&mut ImageServiceChange)) -> ImageServiceChange {
        let mut change = service();
        edit(&mut change);
        change
    }

    /// Only an image is a worker: a Deployment and nothing that takes connections.
    #[test]
    fn only_an_image_is_a_worker() {
        let plan = planned(service(), None).unwrap();
        let deployment = created(&plan, "Deployment").unwrap();
        let container = &deployment["spec"]["template"]["spec"]["containers"][0];
        assert_eq!(container["image"], "nginx:1.27");
        assert!(container["readinessProbe"].is_null());
        assert!(created(&plan, "Service").is_none());
        assert!(created(&plan, "Ingress").is_none());
    }

    /// A rolling restart drops no request: a new pod is ready before it gets one, and an old pod
    /// serves until the Service has let go of it.
    #[test]
    fn a_service_with_a_port_restarts_without_dropping_requests() {
        let plan = planned(with(|c| c.port = Some(8080)), None).unwrap();
        let deployment = created(&plan, "Deployment").unwrap();
        let container = &deployment["spec"]["template"]["spec"]["containers"][0];
        assert!(container["readinessProbe"]["tcpSocket"].is_object());
        assert_eq!(
            container["lifecycle"],
            json!({"preStop": {"sleep": {"seconds": 5}}})
        );
    }

    /// A new service starts from the starting values and sets no CPU limit, so an idle service
    /// reserves little and a busy one is not capped.
    #[test]
    fn a_new_service_starts_from_the_starting_values() {
        let plan = planned(service(), None).unwrap();
        let deployment = created(&plan, "Deployment").unwrap();
        let resources = &deployment["spec"]["template"]["spec"]["containers"][0]["resources"];
        assert_eq!(
            *resources,
            json!({
                "requests": {"cpu": starting::CPU, "memory": starting::MEMORY},
                "limits": {"memory": starting::MEMORY_LIMIT},
            })
        );
    }

    /// A port adds a Service, with the more ports after it, and a readiness probe; a host an
    /// Ingress, with HTTPS where the cluster has an issuer.
    #[test]
    fn a_port_and_a_host_open_the_service() {
        let change = with(|c| {
            c.port = Some(80);
            c.more_ports = vec![9090];
            c.host = Some(" web.example.com ".to_owned());
        });
        let plan = planned(change, Some("letsencrypt")).unwrap();
        let service = created(&plan, "Service").unwrap();
        assert_eq!(
            service["spec"]["ports"],
            json!([{"name": "http", "port": 80, "targetPort": 80},
                   {"name": "port-9090", "port": 9090, "targetPort": 9090}])
        );
        let deployment = created(&plan, "Deployment").unwrap();
        assert_eq!(
            deployment["spec"]["template"]["spec"]["containers"][0]["readinessProbe"],
            json!({"tcpSocket": {"port": 80}})
        );
        let ingress = created(&plan, "Ingress").unwrap();
        assert_eq!(ingress["spec"]["rules"][0]["host"], "web.example.com");
        assert_eq!(ingress["spec"]["tls"][0]["secretName"], "web-tls");
        assert_eq!(
            ingress["metadata"]["annotations"]["cert-manager.io/cluster-issuer"],
            "letsencrypt"
        );
    }

    /// Plain values go in `<name>-env` unless asked not to, a literal `$(` too; a Secret key and
    /// a value that expands other variables stay in the Deployment.
    #[test]
    fn variables_go_in_a_secret_unless_they_cannot() {
        let variables = vec![
            ServiceVariable {
                name: "MODE".to_owned(),
                value: "production".to_owned(),
                value_from: None,
                expands: false,
            },
            ServiceVariable {
                name: "TOKEN".to_owned(),
                value: "a$(PORT)b".to_owned(),
                value_from: None,
                expands: false,
            },
            ServiceVariable {
                name: "URL".to_owned(),
                value: "http://$(HOST)".to_owned(),
                value_from: None,
                expands: true,
            },
            ServiceVariable {
                name: "PASSWORD".to_owned(),
                value: String::new(),
                value_from: Some(EnvValueFrom {
                    secret_name: Some("db-app".to_owned()),
                    config_map_name: None,
                    key: Some("password".to_owned()),
                    field_path: None,
                }),
                expands: false,
            },
        ];
        let kept = planned(with(|c| c.variables = variables.clone()), None).unwrap();
        let secret = created(&kept, "Secret").unwrap();
        assert_eq!(secret["metadata"]["name"], "web-env");
        assert_eq!(
            secret["stringData"],
            json!({"MODE": "production", "TOKEN": "a$(PORT)b"})
        );
        let container =
            &created(&kept, "Deployment").unwrap()["spec"]["template"]["spec"]["containers"][0];
        assert_eq!(container["envFrom"][0]["secretRef"]["name"], "web-env");
        let names: Vec<&str> = container["env"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["name"].as_str())
            .collect();
        assert_eq!(names, ["URL", "PASSWORD"]);

        let plain = planned(
            with(|c| {
                c.variables = variables;
                c.secret_variables = false;
            }),
            None,
        )
        .unwrap();
        assert!(created(&plain, "Secret").is_none());
    }

    /// A Compose file may name a variable `discovery.type`; kube-apiserver judges the name in the
    /// plan's dry run, not a stricter rule here.
    #[test]
    fn a_variable_name_kubernetes_takes_plans() {
        let variable = ServiceVariable {
            name: "discovery.type".to_owned(),
            value: "single-node".to_owned(),
            value_from: None,
            expands: false,
        };
        let plan = planned(with(|c| c.variables = vec![variable]), None).unwrap();
        let secret = created(&plan, "Secret").unwrap();
        assert_eq!(
            secret["stringData"],
            json!({"discovery.type": "single-node"})
        );
    }

    /// A volume makes one replica that is recreated, not rolled, with a claim per volume.
    #[test]
    fn a_volume_runs_one_replica_recreated() {
        let change = with(|c| {
            c.replicas = 3;
            c.volumes = vec![ServiceVolume {
                name: "data".to_owned(),
                mount_path: "/data".to_owned(),
                size: "1Gi".to_owned(),
                read_only: false,
            }];
        });
        let plan = planned(change, None).unwrap();
        let claim = created(&plan, "PersistentVolumeClaim").unwrap();
        assert_eq!(claim["metadata"]["name"], "web-data");
        assert_eq!(claim["spec"]["resources"]["requests"]["storage"], "1Gi");
        let deployment = created(&plan, "Deployment").unwrap();
        assert_eq!(deployment["spec"]["replicas"], 1);
        assert_eq!(deployment["spec"]["strategy"]["type"], "Recreate");
        assert_eq!(
            deployment["spec"]["template"]["spec"]["volumes"][0]["persistentVolumeClaim"]["claimName"],
            "web-data"
        );
    }

    /// A private registry is a `dockerconfigjson` Secret the pods pull with.
    #[test]
    fn a_private_registry_is_a_secret_the_pods_pull_with() {
        let change = with(|c| {
            c.registry = Some(RegistryLogin {
                server: "ghcr.io".to_owned(),
                username: "acme".to_owned(),
                password: "token".to_owned(),
            });
        });
        let plan = planned(change, None).unwrap();
        let secret = created(&plan, "Secret").unwrap();
        assert_eq!(secret["type"], "kubernetes.io/dockerconfigjson");
        let config: Value =
            serde_json::from_str(secret["stringData"][".dockerconfigjson"].as_str().unwrap())
                .unwrap();
        assert_eq!(config["auths"]["ghcr.io"]["auth"], "YWNtZTp0b2tlbg==");
        let deployment = created(&plan, "Deployment").unwrap();
        assert_eq!(
            deployment["spec"]["template"]["spec"]["imagePullSecrets"],
            json!([{"name": "web-registry"}])
        );
    }

    /// A login the project already has is pulled with as it is; no Secret is made.
    #[test]
    fn a_saved_registry_login_is_reused() {
        let change = with(|c| c.pull_secret = Some("team-registry".to_owned()));
        let plan = planned(change, None).unwrap();
        assert!(created(&plan, "Secret").is_none());
        let deployment = created(&plan, "Deployment").unwrap();
        assert_eq!(
            deployment["spec"]["template"]["spec"]["imagePullSecrets"],
            json!([{"name": "team-registry"}])
        );
    }

    /// Strict pods run as non-root and drop every capability, Compatible ones do not; both keep
    /// the runtime's seccomp profile and no privilege escalation, and neither mounts the service
    /// account's token.
    #[test]
    fn each_profile_writes_its_settings() {
        for (security, non_root, capabilities) in [
            (
                PodSecurityLevel::Restricted,
                json!(true),
                json!({"drop": ["ALL"]}),
            ),
            (PodSecurityLevel::Baseline, Value::Null, Value::Null),
        ] {
            let plan = planned(with(|c| c.security = security), None).unwrap();
            let pod = &created(&plan, "Deployment").unwrap()["spec"]["template"]["spec"];
            assert_eq!(pod["securityContext"]["runAsNonRoot"], non_root);
            assert_eq!(
                pod["securityContext"]["seccompProfile"]["type"],
                "RuntimeDefault"
            );
            let container = &pod["containers"][0]["securityContext"];
            assert_eq!(container["allowPrivilegeEscalation"], false);
            assert_eq!(container["capabilities"], capabilities);
            assert_eq!(pod["automountServiceAccountToken"], false);
        }
    }

    /// Init containers wait for each host in turn, as nobody, so a restricted pod starts them.
    #[test]
    fn init_containers_wait_for_each_host() {
        let change = with(|c| {
            c.security = PodSecurityLevel::Restricted;
            c.wait_for = Some(WaitFor {
                hosts: vec![HostPort {
                    host: "db".to_owned(),
                    port: 5432,
                }],
                image: "busybox:1.37".to_owned(),
            });
        });
        let plan = planned(change, None).unwrap();
        let pod = &created(&plan, "Deployment").unwrap()["spec"]["template"]["spec"];
        assert_eq!(pod["initContainers"][0]["name"], "wait-1");
        assert_eq!(
            pod["initContainers"][0]["command"][2],
            "until nc -z -w 2 db 5432; do sleep 2; done"
        );
        assert_eq!(
            pod["initContainers"][0]["securityContext"],
            json!({"allowPrivilegeEscalation": false, "capabilities": {"drop": ["ALL"]},
                   "runAsNonRoot": true, "runAsUser": 65534})
        );
    }

    /// The form's rules are the server's.
    #[test]
    fn a_request_the_form_would_refuse_plans_nothing() {
        let code = |change: ImageServiceChange| planned(change, None).unwrap_err().code;
        assert_eq!(code(with(|c| c.name = "Web".to_owned())), "invalid_name");
        assert_eq!(code(with(|c| c.image = "-x".to_owned())), "invalid_image");
        assert_eq!(code(with(|c| c.replicas = 0)), "invalid_replicas");
        assert_eq!(code(with(|c| c.replicas = 21)), "invalid_replicas");
        assert_eq!(
            code(with(|c| c.host = Some("web.example.com".to_owned()))),
            "host_without_port"
        );
        assert_eq!(
            code(with(|c| c.volumes = vec![ServiceVolume {
                name: "data".to_owned(),
                mount_path: "data".to_owned(),
                size: "1Gi".to_owned(),
                read_only: false,
            }])),
            "relative_mount_path"
        );
        assert_eq!(
            code(with(|c| c.registry = Some(RegistryLogin {
                server: "ghcr.io".to_owned(),
                username: String::new(),
                password: "x".to_owned(),
            }))),
            "invalid_registry"
        );
    }
}
