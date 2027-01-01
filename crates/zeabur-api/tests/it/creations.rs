//! Objects written as YAML, against an in-memory cluster: the plan dry-runs each object as the
//! person and says which document a refusal is about; the apply creates them in dependency order
//! and, refused half-way, names what it created; a Secret's values never come back.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::Router;
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_api::settings::{DomainSettings, Settings};
    use zeabur_core::problem::{Status, StatusCause, StatusDetails};
    use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
    use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Service};
    use zeabur_kube::k8s_openapi::api::networking::v1::Ingress;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects, ServedResource, WriteBody};

    use crate::common::{app, apply_body, send};
    use crate::support::TestApi;

    const DEPLOYMENT: &str = "apiVersion: apps/v1
kind: Deployment
metadata:
  name: api
spec:
  selector:
    matchLabels: {app: api}
  template:
    metadata:
      labels: {app: api}
    spec:
      containers:
        - name: api
          image: example/api:1
          envFrom:
            - secretRef: {name: api-env}
";
    const SERVICE: &str = "apiVersion: v1
kind: Service
metadata:
  name: api
spec:
  selector: {app: api}
  ports:
    - port: 80
";
    const SECRET: &str = "apiVersion: v1
kind: Secret
metadata:
  name: api-env
stringData:
  TOKEN: s3cr3t-t0ken
";

    fn cluster() -> MemoryCluster {
        let namespace: Namespace = serde_json::from_value(json!({"metadata": {"name": "shop",
            "labels": {"zeabur.com/project": "true"}}}))
        .unwrap();
        let web: Deployment = serde_json::from_value(json!({
            "metadata": {"name": "web", "namespace": "shop", "resourceVersion": "7"},
            "spec": {"selector": {"matchLabels": {"app": "web"}},
                     "template": {"metadata": {"labels": {"app": "web"}},
                                  "spec": {"containers": [{"name": "web", "image": "web:1"}]}}}
        }))
        .unwrap();
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: Vec::new(),
                ..Identity::default()
            },
            namespaces: vec![namespace],
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    deployments: vec![web],
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        })
    }

    fn creates(documents: &[&str]) -> Value {
        json!({"changes": documents.iter().map(|y| json!({"op": "create", "yaml": y})).collect::<Vec<_>>()})
    }

    async fn plan(app: &Router, request: &Value) -> (StatusCode, Value) {
        send(app, "POST", "/api/v1/projects/shop/plan", Some(request)).await
    }

    async fn apply(app: &Router, request: &Value, planned: &Value) -> (StatusCode, Value) {
        send(
            app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&request["changes"], planned)),
        )
        .await
    }

    fn widget(group: &str) -> String {
        format!("apiVersion: {group}/v1\nkind: Widget\nmetadata: {{name: demo}}\n")
    }

    #[tokio::test]
    async fn two_served_versions_of_one_widget_are_a_duplicate() {
        let cluster = cluster();
        cluster.update(|s| {
            for version in ["v1", "v2"] {
                s.served.push(ServedResource::readable(
                    "a.example",
                    version,
                    "widgets",
                    "Widget",
                    true,
                ));
            }
        });
        let first = widget("a.example");
        let second = first.replace("/v1", "/v2");
        let (status, problem) = plan(&app(&cluster), &creates(&[&first, &second])).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{problem}");
        assert_eq!(problem["code"], "duplicate_object");
    }

    async fn widgets(first: &str, second: &str) -> (MemoryCluster, Router, Value, Value) {
        let cluster = cluster();
        cluster.update(|s| {
            for group in [first, second] {
                s.served.push(ServedResource::readable(
                    group, "v1", "widgets", "Widget", true,
                ));
            }
        });
        let app = app(&cluster);
        let request = creates(&[&widget(first), &widget(second)]);
        let (status, planned) = plan(&app, &request).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert_eq!(
            cluster.inspect(|s| (s.dry_runs, s.writes.len())),
            Some((2, 0))
        );
        (cluster, app, request, planned)
    }

    #[tokio::test]
    async fn an_apply_writes_same_named_widgets_in_both_api_groups() {
        for (first, second) in [("a.example", "b.example"), ("b.example", "a.example")] {
            let (cluster, app, request, planned) = widgets(first, second).await;
            let (status, answer) = apply(&app, &request, &planned).await;
            assert_eq!(status, StatusCode::OK, "{answer}");
            assert_eq!(
                cluster.inspect(|s| (s.dry_runs, s.writes.len())),
                Some((2, 2))
            );
            assert_eq!(
                answer["applied"][0]["target"]["apiVersion"],
                format!("{first}/v1")
            );
            assert_eq!(
                answer["applied"][1]["target"]["apiVersion"],
                format!("{second}/v1")
            );
        }
    }

    #[tokio::test]
    async fn a_widget_refused_since_the_review_stops_the_apply_after_the_first() {
        let (cluster, app, request, planned) = widgets("a.example", "b.example").await;
        let target = zeabur_kube::ResourceRef::new("b.example", "v1", "widgets", "Widget")
            .target("shop", "demo");
        cluster.update(|s| {
            s.target_admission_refusals
                .insert(target, refuse(422, "Invalid", "widget refused"));
        });
        let (status, problem) = apply(&app, &request, &planned).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(problem["at"]["change"], 1);
        assert_eq!(problem["applied"][0]["name"], "demo", "{problem}");
        assert_eq!(problem["failed"]["step"], 1);
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(1));
    }

    fn refuse(code: u16, reason: &str, message: &str) -> Status {
        Status::new(code, reason, message)
    }

    #[tokio::test]
    async fn a_created_database_without_a_disk_is_said_before_it_is_created() {
        let database = DEPLOYMENT.replace("example/api:1", "postgres:17");
        let (status, planned) = plan(&app(&cluster()), &creates(&[&database, SECRET])).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let gap = &planned["gaps"][0];
        assert_eq!(gap["rule"], "ephemeral-data");
        assert_eq!(gap["message"]["params"]["path"], "/var/lib/postgresql/data");
    }

    /// Given a Deployment, a Service and a Secret written in that order, the plan dry-runs each
    /// as the person, lists them Secret first, each naming its document, and hides the Secret's
    /// value; the apply creates them in that order with the value.
    #[tokio::test]
    async fn objects_are_planned_by_dry_run_and_created_in_dependency_order() {
        let cluster = cluster();
        let app = app(&cluster);
        let (status, planned) = plan(&app, &creates(&[DEPLOYMENT, SERVICE, SECRET])).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert_eq!(cluster.inspect(|s| s.writes.is_empty()), Some(true));
        let order: Vec<(&str, u64)> = planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| {
                (
                    o["target"]["kind"].as_str().unwrap(),
                    o["change"].as_u64().unwrap(),
                )
            })
            .collect();
        assert_eq!(order, [("Secret", 2), ("Service", 1), ("Deployment", 0)]);
        // The server's answer, which keeps `stringData` in `data`.
        assert_eq!(planned["objects"][0]["after"]["data"]["TOKEN"], "(hidden)");
        assert_eq!(planned["gaps"], Value::Null);

        let (status, applied) =
            apply(&app, &creates(&[DEPLOYMENT, SERVICE, SECRET]), &planned).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        let names: Vec<&str> = writes
            .iter()
            .map(|w| w.target.resource.kind.as_str())
            .collect();
        assert_eq!(names, ["Secret", "Service", "Deployment"]);
        let WriteBody::Create(secret) = &writes[0].body else {
            panic!("a creation is a POST");
        };
        assert_eq!(secret["stringData"]["TOKEN"], "s3cr3t-t0ken");
        assert_eq!(secret["metadata"]["namespace"], "shop");
    }

    /// A create can leave a Secret's values to the apply: the plan shows a stand-in, and each
    /// apply makes a value as asked. Only a Secret takes them, of 12 to 64 bytes.
    #[tokio::test]
    async fn a_secret_create_leaves_its_generated_values_to_the_apply() {
        let secret = |kind: &str| {
            json!({"changes": [{"op": "create",
                "object": {"apiVersion": "v1", "kind": kind, "metadata": {"name": "backup"}},
                "generate": {"RESTIC_PASSWORD": {"bytes": 16, "encoding": "hex"}}}]})
        };
        let cluster = cluster();
        let app = app(&cluster);
        let (status, refused) = plan(&app, &secret("ConfigMap")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");

        let request = secret("Secret");
        let (status, planned) = plan(&app, &request).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let object = &planned["objects"][0];
        assert_eq!(
            object["write"]["body"]["stringData"]["RESTIC_PASSWORD"],
            zeabur_plan::FILLED_AT_APPLY
        );
        let mut tampered = planned.clone();
        tampered["objects"][0]["fills"][0]["values"]["RESTIC_PASSWORD"]["bytes"] = json!(4);
        let (status, refused) = apply(&app, &request, &tampered).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");

        let (status, applied) = apply(&app, &request, &planned).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        let WriteBody::Create(written) = &writes[0].body else {
            panic!("a creation is a POST");
        };
        let password = written["stringData"]["RESTIC_PASSWORD"].as_str().unwrap();
        assert_eq!(password.len(), 32, "{password}");
        assert!(
            password.bytes().all(|b| b.is_ascii_hexdigit()),
            "{password}"
        );
    }

    /// What kube-apiserver warns about the plan's dry runs, of the object and of a Pod it starts,
    /// is shown at the object; an object without warnings has none.
    #[tokio::test]
    async fn the_plan_shows_what_its_dry_runs_warn_about() {
        let cluster = cluster();
        let deprecated = "apps/v1 Deployment field is deprecated";
        let pod_security = "would violate PodSecurity \"restricted:latest\": runAsNonRoot != true";
        cluster.update(|s| {
            s.write_warnings
                .insert("Deployment/api".to_owned(), vec![deprecated.to_owned()]);
            s.write_warnings
                .insert("Pod/api-dry-run-".to_owned(), vec![pod_security.to_owned()]);
        });
        let (status, planned) = plan(&app(&cluster), &creates(&[DEPLOYMENT, SERVICE])).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let warnings: Vec<(&str, &Value)> = planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| (o["target"]["kind"].as_str().unwrap(), &o["warnings"]))
            .collect();
        assert_eq!(
            warnings,
            [
                ("Service", &Value::Null),
                ("Deployment", &json!([deprecated, pod_security])),
            ]
        );
    }

    /// A warning that quotes a value of a Secret the plan writes, as written or in base64, shows
    /// it hidden, as a refusal does.
    #[tokio::test]
    async fn a_warning_never_quotes_a_secret_value() {
        let cluster = cluster();
        cluster.update(|s| {
            s.write_warnings.insert(
                "Deployment/api".to_owned(),
                vec!["env TOKEN=s3cr3t-t0ken (czNjcjN0LXQwa2Vu) is plain text".to_owned()],
            );
        });
        let (status, planned) = plan(&app(&cluster), &creates(&[DEPLOYMENT, SECRET])).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let deployment = planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["target"]["kind"] == "Deployment")
            .unwrap();
        assert_eq!(
            deployment["warnings"],
            json!(["env TOKEN=(hidden) ((hidden)) is plain text"])
        );
    }

    /// The "Docker image" form sends the service, and the server makes its objects: a Deployment,
    /// its Service, an Ingress asking the configured issuer for HTTPS, and a volume claim, planned
    /// without discovery and created claim first, Ingress last. Its YAML hand-off is a draft that
    /// creates the same objects in plan order, and plans.
    #[tokio::test]
    async fn a_service_from_an_image_is_created_without_discovery() {
        let cluster = cluster();
        let settings = Settings {
            domains: DomainSettings {
                cluster_issuer: Some("letsencrypt".to_owned()),
                ..DomainSettings::default()
            },
            ..Settings::default()
        };
        let app = TestApi::new(&cluster).with_settings(settings).router();
        let change = json!({"name": "site", "image": "ghcr.io/acme/site:1.4", "port": 8080,
            "host": "site-shop.apps.example.com", "replicas": 1, "secretVariables": true,
            "security": "baseline", "volumes": [{"name": "data", "mountPath": "/data", "size": "1Gi"}]});
        let (status, draft) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/image-service/yaml",
            Some(&change),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{draft}");
        let created = draft["changes"].as_array().unwrap();
        assert!(created.iter().all(|c| c["op"] == "create"), "{draft}");
        let kinds: Vec<&Value> = created.iter().map(|c| &c["object"]["kind"]).collect();
        assert_eq!(
            kinds,
            ["PersistentVolumeClaim", "Deployment", "Service", "Ingress"]
        );
        let (status, planned) = plan(&app, &json!({"changes": draft["changes"]})).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let mut op = change.clone();
        op["op"] = json!("createImageService");
        let request = json!({"changes": [op]});
        let (status, planned) = plan(&app, &request).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let (status, applied) = apply(&app, &request, &planned).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        let kinds: Vec<&str> = writes
            .iter()
            .map(|w| w.target.resource.kind.as_str())
            .collect();
        assert_eq!(
            kinds,
            ["PersistentVolumeClaim", "Deployment", "Service", "Ingress"]
        );
        let WriteBody::Create(ingress) = &writes[3].body else {
            panic!("a creation is a POST");
        };
        assert_eq!(
            ingress["metadata"]["annotations"]["cert-manager.io/cluster-issuer"],
            "letsencrypt"
        );
        assert_eq!(ingress["spec"]["tls"][0]["secretName"], "site-tls");
        assert_eq!(ingress["metadata"]["namespace"], "shop");
    }

    /// The YAML hand-off keeps the variables' values: the person edits the objects the form
    /// would create, so nothing in them is hidden.
    #[tokio::test]
    async fn the_yaml_hand_off_keeps_secret_values() {
        let cluster = cluster();
        let change = json!({"name": "site", "image": "ghcr.io/acme/site:1.4",
            "replicas": 1, "secretVariables": true, "security": "baseline",
            "variables": [{"name": "TOKEN", "value": "s3cr3t"}]});
        let (status, draft) = send(
            &app(&cluster),
            "POST",
            "/api/v1/projects/shop/image-service/yaml",
            Some(&change),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{draft}");
        let secret = draft["changes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["object"]["kind"] == "Secret")
            .unwrap();
        assert_eq!(
            secret["object"]["stringData"]["TOKEN"], "s3cr3t",
            "{secret}"
        );
    }

    /// A hostname added to a service whose Ingress has no HTTPS yet gets it from the chart's
    /// `ClusterIssuer`: the apply patches in cert-manager's annotation and a `tls` entry whose
    /// Secret is named after the Ingress, as a new service's is, and the plan says so.
    #[tokio::test]
    async fn a_domain_added_to_an_ingress_gets_https_from_the_charts_issuer() {
        let cluster = cluster();
        let service: Service = serde_json::from_value(json!({
            "metadata": {"name": "web", "namespace": "shop"},
            "spec": {"selector": {"app": "web"}, "ports": [{"port": 8080}]}
        }))
        .unwrap();
        let ingress: Ingress = serde_json::from_value(json!({
            "metadata": {"name": "web", "namespace": "shop", "resourceVersion": "3"},
            "spec": {"rules": [{"host": "web.example.com", "http": {"paths": [{
                "path": "/", "pathType": "Prefix",
                "backend": {"service": {"name": "web", "port": {"number": 8080}}}}]}}]}
        }))
        .unwrap();
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            objects.services.push(service);
            objects.ingresses.push(ingress);
        });
        let settings = Settings {
            domains: DomainSettings {
                suffixes: Vec::new(),
                cluster_issuer: Some("letsencrypt".to_owned()),
            },
            ..Settings::default()
        };
        let app = TestApi::new(&cluster).with_settings(settings).router();
        let request = json!({"changes": [{"op": "addDomain",
            "workload": {"kind": "Deployment", "name": "web"}, "hostname": "www.example.com"}]});
        let (status, planned) = plan(&app, &request).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert_eq!(
            planned["warnings"],
            json!([{"type": "httpsCertificate", "hostname": "www.example.com", "issuer": "letsencrypt"}])
        );
        let (status, applied) = apply(&app, &request, &planned).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let ingress = cluster
            .inspect(|s| s.objects["shop"].ingresses[0].clone())
            .unwrap();
        let ingress = serde_json::to_value(ingress).unwrap();
        assert_eq!(
            ingress["metadata"]["annotations"],
            json!({"cert-manager.io/cluster-issuer": "letsencrypt"})
        );
        assert_eq!(
            ingress["spec"]["tls"],
            json!([{"hosts": ["www.example.com"], "secretName": "web-tls"}])
        );
    }

    /// A create the person's rights do not allow is refused at the plan's dry run, at its
    /// document, with what was denied.
    #[tokio::test]
    async fn a_create_the_rights_refuse_is_refused_at_the_plan() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_writes.insert("Service/api".to_owned());
        });
        let app = app(&cluster);
        let (status, problem) = plan(&app, &creates(&[DEPLOYMENT, SERVICE])).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(problem["at"]["change"], 1, "{problem}");
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    /// An object a client built, not YAML, is dry-run at the plan too: a name kube-apiserver
    /// refuses is refused before the plan is shown.
    #[tokio::test]
    async fn a_built_object_kube_apiserver_refuses_is_refused_at_the_plan() {
        let cluster = cluster();
        cluster.update(|s| {
            s.admission_refusals.insert(
                "ConfigMap/shared.".to_owned(),
                refuse(
                    422,
                    "Invalid",
                    "ConfigMap \"shared.\" is invalid: metadata.name: Invalid value: \
                     \"shared.\": a lowercase RFC 1123 subdomain must consist of lower case \
                     alphanumeric characters, '-' or '.'",
                )
                .with_details(StatusDetails {
                    name: "shared.".to_owned(),
                    kind: "ConfigMap".to_owned(),
                    ..StatusDetails::default()
                }),
            );
        });
        let app = app(&cluster);
        let request = json!({"changes": [{"op": "create", "object": {
            "apiVersion": "v1", "kind": "ConfigMap", "metadata": {"name": "shared."}
        }}]});
        let (status, problem) = plan(&app, &request).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(problem["at"]["change"], 0, "{problem}");
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    /// A quota's refusal at the dry run is `quota-exceeded`, at its document.
    #[tokio::test]
    async fn a_create_over_a_quota_is_refused_at_the_plan() {
        let cluster = cluster();
        cluster.update(|s| {
            s.admission_refusals.insert(
                "Deployment/api".to_owned(),
                refuse(
                    403,
                    "Forbidden",
                    "deployments.apps \"api\" is forbidden: exceeded quota: count, requested: \
                     count/deployments.apps=1, used: count/deployments.apps=1, limited: \
                     count/deployments.apps=1",
                ),
            );
        });
        let app = app(&cluster);
        let (status, problem) = plan(&app, &creates(&[SERVICE, DEPLOYMENT])).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(problem["kind"], "quota-exceeded");
        assert_eq!(problem["at"]["change"], 1);
    }

    /// A policy that quotes a Secret's value in its refusal does not pass the value on, as
    /// written or as base64.
    #[tokio::test]
    async fn a_refusal_never_quotes_a_secret_value() {
        let cluster = cluster();
        cluster.update(|s| {
            s.admission_refusals.insert(
                "Secret/api-env".to_owned(),
                refuse(
                    400,
                    "BadRequest",
                    "admission webhook \"secrets.example.com\" denied the request: TOKEN \
                     s3cr3t-t0ken (czNjcjN0LXQwa2Vu) is a known leaked token",
                ),
            );
        });
        let app = app(&cluster);
        let (status, problem) = plan(&app, &creates(&[SECRET])).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(problem["kind"], "policy-denied");
        assert_eq!(problem["at"]["change"], 0);
        let text = problem.to_string();
        assert!(!text.contains("s3cr3t"), "{text}");
        assert!(!text.contains("czNjcjN0LXQwa2Vu"), "{text}");
    }

    /// The values of a Secret are hidden in what the cluster said, and nowhere else: a refusal
    /// keeps its kind, its objects and what was written also when a value is a word of the answer.
    #[tokio::test]
    async fn a_refusal_keeps_its_reason_whatever_the_secret_values_are() {
        for word in [
            "no",
            "policy-denied",
            "Deployment",
            "apps/v1",
            "api",
            "create",
            "BadRequest",
            "admission webhook",
            "denied the request",
            "hidden",
        ] {
            let secret = format!("{SECRET}  WORD: \"{word}\"\n");
            let request = creates(&[DEPLOYMENT, SERVICE, &secret]);
            let cluster = cluster();
            let app = app(&cluster);
            let (status, planned) = plan(&app, &request).await;
            assert_eq!(status, StatusCode::OK, "{word}: {planned}");
            cluster.update(|s| {
                s.write_refusals.insert(
                    "Deployment/api".to_owned(),
                    refuse(
                        400,
                        "BadRequest",
                        "admission webhook \"images.example.com\" denied the request: no image \
                         for s3cr3t-t0ken",
                    ),
                );
            });
            let (status, problem) = apply(&app, &request, &planned).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{word}: {problem}");
            assert_eq!(problem["kind"], "policy-denied", "{word}");
            assert_eq!(problem["kubernetes"]["reason"], "BadRequest", "{word}");
            let object = &problem["failed"]["object"];
            let named = ["verb", "apiVersion", "kind", "name"].map(|key| &object[key]);
            assert_eq!(named, ["create", "apps/v1", "Deployment", "api"], "{word}");
            let applied = problem["applied"].as_array().unwrap();
            let applied: Vec<[&Value; 2]> = applied
                .iter()
                .map(|a| ["kind", "name"].map(|key| &a[key]))
                .collect();
            assert_eq!(
                applied,
                [["Secret", "api-env"], ["Service", "api"]],
                "{word}"
            );
            assert!(!problem.to_string().contains("s3cr3t-t0ken"), "{problem}");
        }
    }

    /// A webhook may answer its whole refusal as the reason, and any text as the details.
    #[tokio::test]
    async fn a_secret_value_in_any_part_of_the_clusters_answer_is_hidden() {
        let cluster = cluster();
        cluster.update(|s| {
            let quoted = || "TOKEN s3cr3t-t0ken".to_owned();
            let refusal = refuse(422, &quoted(), &quoted()).with_details(StatusDetails {
                kind: quoted(),
                name: quoted(),
                group: quoted(),
                causes: vec![StatusCause {
                    field: quoted(),
                    reason: quoted(),
                    message: quoted(),
                }],
                ..StatusDetails::default()
            });
            s.admission_refusals
                .insert("Secret/api-env".to_owned(), refusal);
        });
        let (status, problem) = plan(&app(&cluster), &creates(&[SECRET])).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(problem["kubernetes"]["message"], "TOKEN (hidden)");
        assert!(!problem.to_string().contains("s3cr3t-t0ken"), "{problem}");
    }

    /// Refused after some objects were written, the apply names them and the document refused;
    /// deleting them is a plan like any other.
    #[tokio::test]
    async fn a_partial_apply_names_what_it_created_for_the_cleanup() {
        let cluster = cluster();
        cluster.update(|s| {
            s.write_refusals.insert(
                "Deployment/api".to_owned(),
                refuse(403, "Forbidden", "exceeded quota: count"),
            );
        });
        let app = app(&cluster);
        let (status, planned) = plan(&app, &creates(&[DEPLOYMENT, SERVICE, SECRET])).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let (status, problem) =
            apply(&app, &creates(&[DEPLOYMENT, SERVICE, SECRET]), &planned).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(problem["at"]["change"], 0);
        let applied: Vec<(&str, &str)> = problem["applied"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| (a["kind"].as_str().unwrap(), a["name"].as_str().unwrap()))
            .collect();
        assert_eq!(applied, [("Secret", "api-env"), ("Service", "api")]);

        let changes: Vec<Value> = problem["applied"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| {
                assert!(a.get("plural").is_none());
                let target = planned["objects"].as_array().unwrap().iter()
                    .map(|o| &o["target"])
                    .find(|t| ["apiVersion","kind","name"].iter().all(|key| t[*key] == a[*key]))
                    .unwrap();
                let api_version = a["apiVersion"].as_str().unwrap();
                let (group, version) = api_version.rsplit_once('/').unwrap_or(("", api_version));
                json!({"op": "delete", "name": a["name"], "resourceVersion": a["resourceVersion"],
                       "resource": {"group": group, "version": version, "resource": target["plural"]}})
            })
            .collect();
        let (status, cleanup) = plan(&app, &json!({"changes": changes})).await;
        assert_eq!(status, StatusCode::OK, "{cleanup}");
        let (status, deleted) = apply(&app, &json!({"changes": changes}), &cleanup).await;
        assert_eq!(status, StatusCode::OK, "{deleted}");
        let (status, again) = plan(&app, &creates(&[SECRET])).await;
        assert_eq!(status, StatusCode::OK, "the Secret is gone: {again}");
    }

    /// A name that exists is refused by the dry run, not updated, at the document's
    /// `metadata.name`.
    #[tokio::test]
    async fn a_name_that_exists_is_refused() {
        let cluster = cluster();
        let app = app(&cluster);
        let web = DEPLOYMENT.replace("name: api\n", "name: web\n");
        let (status, problem) = plan(&app, &creates(&[SERVICE, &web])).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(
            problem["at"],
            json!({"change": 1, "field": "metadata.name"})
        );
        assert_eq!(problem["summary"]["key"], "problem.summary.already-exists");
    }

    /// What the planner refuses names its document, and its field or line.
    #[tokio::test]
    async fn a_refused_document_is_named_with_its_field_or_line() {
        let cluster = cluster();
        let app = app(&cluster);
        for (yaml, kind, at) in [
            (
                "apiVersion: v1\nkind: Namespace\nmetadata:\n  name: other\n",
                "refused",
                json!({"change": 1, "field": "kind"}),
            ),
            (
                "apiVersion: v1\nkind: ConfigMap\nmetadata:\n  name: a\n  namespace: prod\n",
                "refused",
                json!({"change": 1, "field": "metadata.namespace"}),
            ),
            (
                "apiVersion: v1\nkind: ConfigMap\nmetadata:\n  name: a\n   data: x\n",
                "bad-request",
                json!({"change": 1}),
            ),
        ] {
            let (status, problem) = plan(&app, &creates(&[SERVICE, yaml])).await;
            assert!(status.is_client_error(), "{problem}");
            assert_eq!(problem["kind"], kind, "{problem}");
            assert_eq!(problem["at"]["change"], at["change"], "{problem}");
            assert_eq!(problem["at"].get("field"), at.get("field"), "{problem}");
            if kind == "bad-request" {
                assert!(problem["at"]["line"].as_u64().is_some(), "{problem}");
            }
        }
        assert_eq!(cluster.inspect(|s| s.dry_runs), Some(0));
    }

    fn certificates() -> ServedResource {
        ServedResource {
            verbs: ["create", "delete", "get", "list"]
                .map(str::to_owned)
                .to_vec(),
            ..ServedResource::readable("cert-manager.io", "v1", "certificates", "Certificate", true)
        }
    }

    /// A custom resource the cluster serves is created at the plural discovery names.
    #[tokio::test]
    async fn a_custom_resource_is_created() {
        let cluster = cluster();
        cluster.update(|s| s.served.push(certificates()));
        let app = app(&cluster);
        let yaml = "apiVersion: cert-manager.io/v1\nkind: Certificate\nmetadata:\n  name: shop\n\
                    spec:\n  secretName: shop-tls\n";
        let (status, planned) = plan(&app, &creates(&[yaml])).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert_eq!(planned["objects"][0]["target"]["plural"], "certificates");
        let (status, applied) = apply(&app, &creates(&[yaml]), &planned).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
    }

    /// A ready-made object from a form is checked against discovery like YAML is: a kind the
    /// cluster does not serve is refused when planned, and is planned once it is served.
    #[tokio::test]
    async fn a_form_object_of_a_kind_the_cluster_does_not_serve_is_refused_when_planned() {
        let cluster = cluster();
        let app = app(&cluster);
        let request = json!({"changes": [{"op": "create", "object": {
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "db"}, "spec": {"instances": 1}
        }}]});
        let (status, refused) = plan(&app, &request).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
        assert!(
            refused["detail"]
                .as_str()
                .unwrap()
                .contains("does not serve"),
            "{refused}"
        );
        cluster.update(|s| {
            s.served.push(ServedResource {
                verbs: ["create", "get", "list"].map(str::to_owned).to_vec(),
                ..ServedResource::readable("postgresql.cnpg.io", "v1", "clusters", "Cluster", true)
            });
        });
        let (status, planned) = plan(&app, &request).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert_eq!(planned["objects"][0]["target"]["plural"], "clusters");
    }

    /// The kinds a person may create: namespaced, not generated, each with a hint; the cluster's
    /// own kinds named apart.
    #[tokio::test]
    async fn the_creatable_kinds_come_from_discovery() {
        let cluster = cluster();
        cluster.update(|s| s.served.push(certificates()));
        let app = app(&cluster);
        let (status, list) = send(&app, "GET", "/api/v1/projects/shop/creatable", None).await;
        assert_eq!(status, StatusCode::OK, "{list}");
        let kinds: Vec<&str> = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k["kind"].as_str().unwrap())
            .collect();
        assert!(kinds.contains(&"Deployment"), "{kinds:?}");
        assert!(kinds.contains(&"Certificate"), "{kinds:?}");
        assert!(!kinds.contains(&"Event"), "{kinds:?}");
        assert!(!kinds.contains(&"Namespace"), "{kinds:?}");
        let certificate = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|k| k["kind"] == "Certificate")
            .unwrap();
        assert_eq!(certificate["custom"], true);
        assert_eq!(certificate["access"], json!({"allowed": false}));
    }

    /// A template Zeabur offers answers with its id; any other is not found.
    #[tokio::test]
    async fn only_an_offered_template_is_found() {
        let cluster = cluster();
        let app = app(&cluster);
        let (status, template) =
            send(&app, "GET", "/api/v1/cluster/templates/error-pages", None).await;
        assert_eq!(status, StatusCode::OK, "{template}");
        assert_eq!(template["id"], "error-pages");
        let (status, problem) =
            send(&app, "GET", "/api/v1/cluster/templates/no-such-app", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{problem}");
    }
}
