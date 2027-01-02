//! Deploying from Git, against an in-memory cluster: the deploy key of a Git service is made at
//! apply and its private half reaches only the Secret the apply creates, never a plan or an answer;
//! a host whose key Zeabur does not pin needs its `known_hosts` lines; a service waiting for its
//! first built image is building, or failed with the build, rather than failing to pull an image
//! that does not exist yet; and a running service whose next build cannot happen says so.

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;
    use std::slice;

    use axum::Router;
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_api::settings::{BuildSettings, Settings};
    use zeabur_core::problem::{Denied, Status};
    use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
    use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Pod};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects, ServedResource, WriteBody};

    use crate::common::{app, apply_body, send};
    use crate::support::TestApi;

    const IMAGE: &str = "zot.zot.svc:5000/shop/site:pending";

    fn namespace(name: &str) -> Namespace {
        serde_json::from_value(json!({"metadata": {"name": name,
            "labels": {"zeabur.com/project": "true"}}}))
        .unwrap()
    }

    fn cluster() -> MemoryCluster {
        let objects = |name: &str| NamespaceObjects {
            namespace: name.to_owned(),
            ..NamespaceObjects::default()
        };
        let cluster = MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: Vec::new(),
                ..Identity::default()
            },
            namespaces: vec![namespace("shop"), namespace("blog")],
            objects: BTreeMap::from([
                ("shop".to_owned(), objects("shop")),
                ("blog".to_owned(), objects("blog")),
            ]),
            ..State::default()
        });
        cluster.update(|s| {
            for (resource, kind) in [("builds", "Build"), ("buildruns", "BuildRun")] {
                s.served.push(ServedResource::readable(
                    "builder.zeabur.com",
                    "v1alpha1",
                    resource,
                    kind,
                    true,
                ));
            }
        });
        cluster
    }

    fn build() -> Value {
        json!({"apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
               "metadata": {"name": "site"},
               "spec": {"builderRef": "dockerfile",
                        "source": {"type": "git", "git": {"url": "git@github.com:acme/site.git", "ref": "main",
                                                          "credentialsRef": {"name": "site-git"}}},
                        "output": {"image": "zot.zot.svc:5000/shop/site"}}})
    }

    /// The API with a build registry, which a Git service needs.
    fn git_app(cluster: &MemoryCluster) -> Router {
        let settings = Settings {
            builds: BuildSettings {
                registry: Some("zot.zot.svc:5000".to_owned()),
            },
            ..Settings::default()
        };
        TestApi::new(cluster).with_settings(settings).router()
    }

    /// A Git service `site` read with a deploy key.
    fn git_service(url: &str, known_hosts: Option<&str>) -> Value {
        let mut access = json!({"type": "deployKey"});
        if let Some(lines) = known_hosts {
            access["knownHosts"] = json!(lines);
        }
        json!({"op": "createBuiltService", "name": "site", "port": 8080,
               "build": {"source": {"type": "git", "url": url, "branch": "main", "access": access},
                         "method": "dockerfile"}})
    }

    async fn plan_and_apply(app: &Router, changes: Value) -> (Value, Value) {
        let request = json!({ "changes": changes });
        let (status, planned) =
            send(app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let (status, applied) = send(
            app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&request["changes"], &planned)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        (planned, applied)
    }

    fn created_secret(cluster: &MemoryCluster) -> Value {
        cluster
            .inspect(|s| s.writes.clone())
            .unwrap()
            .iter()
            .filter(|w| w.target.resource.kind == "Secret")
            .find_map(|w| {
                if let WriteBody::Create(body) = &w.body {
                    Some(body.clone())
                } else {
                    None
                }
            })
            .expect("the Secret is created")
    }

    /// Objects of the same name left from an earlier service, as kubectl leaves a Secret, are
    /// named as existing when the plan is made, not as a change after it.
    #[tokio::test]
    async fn a_service_over_left_over_objects_is_refused_naming_them() {
        let cluster = cluster();
        let app = git_app(&cluster);
        let changes = json!([git_service("git@github.com:acme/site.git", None)]);
        plan_and_apply(&app, changes.clone()).await;
        let request = json!({ "changes": changes });
        let (status, problem) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(problem["summary"]["key"], "problem.summary.already-exists");
        assert_eq!(problem["summary"]["params"]["namespace"], "shop");
        assert!(
            !problem["detail"].as_str().unwrap().contains("changed"),
            "{problem}"
        );
    }

    #[tokio::test]
    async fn creation_keeps_the_source_when_a_second_build_arrives() {
        for shared in [false, true] {
            let cluster = cluster();
            if shared {
                cluster.update(|s| {
                    s.dynamic.push(
                        serde_json::from_value(build_named("other", "dev", &json!({}))).unwrap(),
                    );
                });
            }
            let changes = json!([git_service("git@github.com:acme/site.git", None)]);
            let (plan, _) = plan_and_apply(&git_app(&cluster), changes).await;
            let deployment = plan["objects"]
                .as_array()
                .unwrap()
                .iter()
                .find(|o| o["target"]["kind"] == "Deployment")
                .unwrap();
            let saved = &deployment["after"]["metadata"]["annotations"]["zeabur.com/builds"];
            if !shared {
                cluster.update(|s| {
                    s.dynamic.push(
                        serde_json::from_value(build_named("other", "dev", &json!({}))).unwrap(),
                    );
                });
            }
            assert_eq!(
                site(&cluster).await["buildSources"]["site"]["build"],
                "site"
            );
            assert_eq!(saved, &json!({"site":"site"}).to_string());
        }
    }

    /// The plan lists the Secret with its values hidden and makes no key; the apply makes the key
    /// and creates an `ssh-auth` Secret Zeabur Builder reads, with GitHub's host key; the person
    /// then reads its public half through the `Build`.
    #[tokio::test]
    async fn a_deploy_key_is_made_at_apply_and_reaches_only_its_secret() {
        let cluster = cluster();
        let app = git_app(&cluster);
        let changes = json!([git_service("git@github.com:acme/site.git", None)]);
        let (planned, applied) = plan_and_apply(&app, changes).await;
        assert!(!planned.to_string().contains("PRIVATE KEY"), "{planned}");
        let kinds: Vec<&str> = planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["target"]["kind"].as_str().unwrap())
            .collect();
        assert!(
            kinds.contains(&"Secret") && kinds.contains(&"Build"),
            "{kinds:?}"
        );
        assert!(!applied.to_string().contains("PRIVATE KEY"), "{applied}");
        let secret = created_secret(&cluster);
        assert_eq!(secret["type"], "kubernetes.io/ssh-auth");
        assert_eq!(
            secret["metadata"]["labels"]["builder.zeabur.com/git-credentials"],
            "true"
        );
        let private = secret["stringData"]["ssh-privatekey"].as_str().unwrap();
        assert!(private.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----"));
        assert!(
            secret["stringData"]["known_hosts"]
                .as_str()
                .unwrap()
                .starts_with("github.com ssh-ed25519 ")
        );

        cluster.update(|s| {
            s.secret_values.insert(
                "shop/site-git".to_owned(),
                BTreeMap::from([("ssh-privatekey".to_owned(), private.as_bytes().to_vec())]),
            );
        });
        let (status, public) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/builds/site/deploy-key",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{public}");
        assert_eq!(
            Some(public["publicKey"].as_str().unwrap().to_owned()),
            zeabur_core::ssh::public_key(private)
        );
    }

    /// A host whose key Zeabur does not pin gets no deploy key until the person gives its
    /// `known_hosts` lines, at plan.
    #[tokio::test]
    async fn a_deploy_key_for_a_host_zeabur_does_not_pin_needs_its_lines() {
        let cluster = cluster();
        let app = git_app(&cluster);
        let request = json!({"changes": [git_service("git@git.example.com:acme/site.git", None)]});
        let (status, refusal) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refusal}");
        assert!(refusal["detail"].as_str().unwrap().contains("known_hosts"));
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    /// Another host's key trusts the Ed25519 and ECDSA lines the person gave for that host and
    /// port, and the host check says their fingerprints; lines for another host or only RSA are
    /// refused.
    #[tokio::test]
    async fn a_deploy_key_for_another_host_trusts_the_lines_given() {
        let cluster = cluster();
        let app = git_app(&cluster);
        let ed25519 = "ssh-ed25519 \
            AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
        let given = format!(
            "# git.example.com:2222 SSH-2.0-OpenSSH_9.6\n\
             [git.example.com]:2222 ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQC7\n\
             [git.example.com]:2222 {ed25519}\n\
             git.example.com {ed25519}\n"
        );
        let (status, host) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/deploy-keys/host-keys",
            Some(&json!({"host": "git.example.com:2222", "knownHosts": given})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{host}");
        assert_eq!(
            host["hostKeys"],
            json!([{"algorithm": "ssh-ed25519",
                    "fingerprint": "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU"}])
        );
        let changes = json!([git_service(
            "ssh://git@git.example.com:2222/acme/site.git",
            Some(&given)
        )]);
        plan_and_apply(&app, changes).await;
        assert_eq!(
            created_secret(&cluster)["stringData"]["known_hosts"],
            format!("[git.example.com]:2222 {ed25519}\n")
        );
        for refused in [
            json!({"host": "git.example.com:2222"}),
            json!({"host": "git.example.com:2222",
                   "knownHosts": format!("git.example.com {ed25519}\n")}),
            json!({"host": "git.example.com:2222",
                   "knownHosts": "[git.example.com]:2222 ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQC7\n"}),
        ] {
            let (status, problem) = send(
                &app,
                "POST",
                "/api/v1/projects/shop/deploy-keys/host-keys",
                Some(&refused),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{refused} {problem}");
        }
    }

    /// The cluster answer names the registry builds push to, from the settings.
    #[tokio::test]
    async fn the_cluster_names_the_build_registry() {
        let cluster = cluster();
        let settings = Settings {
            builds: BuildSettings {
                registry: Some("zot.zot.svc:5000".to_owned()),
            },
            ..Settings::default()
        };
        let (status, answer) = send(
            &TestApi::new(&cluster).with_settings(settings).router(),
            "GET",
            "/api/v1/cluster",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(answer["builds"]["registry"], "zot.zot.svc:5000");
    }

    /// Given `site`, which runs `image`, and Builds of the same repository, when `site` is planned
    /// to be deleted, then the answer's warnings and what it deletes.
    async fn deletion_with(
        cluster: MemoryCluster,
        image: &str,
        builds: Vec<Value>,
        with: Value,
    ) -> (Value, Vec<String>) {
        cluster.update(|s| {
            let deployment = json!({"metadata": {"name": "site", "namespace": "shop",
                    "resourceVersion": "3"},
                "spec": {"selector": {"matchLabels": {"app": "site"}},
                    "template": {"metadata": {"labels": {"app": "site"}},
                        "spec": {"containers": [{"name": "site", "image": image}]}}}});
            let objects = s.objects.get_mut("shop").unwrap();
            objects
                .deployments
                .push(serde_json::from_value(deployment).unwrap());
            for build in builds {
                s.dynamic.push(serde_json::from_value(build).unwrap());
            }
        });
        let mut change = json!({"op": "delete", "name": "site", "owned": true,
            "resource": {"group": "apps", "version": "v1", "resource": "deployments"}});
        if !with.is_null() {
            change["with"] = with;
        }
        let request = json!({"changes": [change]});
        let (status, planned) = send(
            &git_app(&cluster),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&request),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let deleted = planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| {
                let name = |key: &str| o["target"][key].as_str().unwrap().to_owned();
                format!("{}/{}", name("kind"), name("name"))
            })
            .collect();
        (planned["warnings"].clone(), deleted)
    }

    /// A `Build` of the repository of `site`, whose newest image has `tag`.
    fn build_named(name: &str, tag: &str, labels: &Value) -> Value {
        let mut build = build();
        build["metadata"] = json!({"name": name, "namespace": "shop", "resourceVersion": "4",
            "labels": labels});
        build["status"] = json!({"lastSuccessfulRun": {"name": "r", "image": format!("zot.zot.svc:5000/shop/site:{tag}@sha256:abc")}});
        build
    }

    #[tokio::test]
    async fn deleting_a_service_warns_when_the_builder_refuses_a_list() {
        for resource in ["builds", "buildruns"] {
            let cluster = cluster();
            cluster.update(|s| {
                s.forbidden_in_namespaces
                    .insert(format!("{resource}.builder.zeabur.com"));
            });
            let builds = vec![build_named("nightly", "other", &json!({}))];
            let (warnings, deleted) = deletion_with(cluster, IMAGE, builds, Value::Null).await;
            assert_eq!(deleted, ["Deployment/site"]);
            let warnings: Vec<zeabur_plan::Warning> = serde_json::from_value(warnings).unwrap();
            assert!(warnings.contains(&zeabur_plan::Warning::BuildsUnknown));
        }
    }

    #[tokio::test]
    async fn deleting_a_service_without_builder_needs_no_build_warning() {
        let cluster = cluster();
        cluster.update(|s| s.served.clear());
        let (warnings, deleted) = deletion_with(cluster, IMAGE, vec![], Value::Null).await;
        assert_eq!(deleted, ["Deployment/site"]);
        assert_eq!(warnings, json!([]));
    }

    /// Given two Builds that push to the repository of `site`, one labelled for it and one that
    /// made another tag, when `site` is deleted, then only its own Build goes, and it is kept when
    /// the person does not choose it.
    #[tokio::test]
    async fn deleting_a_service_selects_only_its_own_build() {
        let image = "zot.zot.svc:5000/shop/site:pending";
        let builds = || {
            vec![
                build_named("nightly", "n1", &json!({})),
                build_named("site", "v2", &json!({"zeabur.com/service": "site"})),
            ]
        };
        let (_, deleted) = deletion_with(cluster(), image, builds(), Value::Null).await;
        assert_eq!(deleted, ["Deployment/site", "Build/site"]);
        let (warnings, deleted) = deletion_with(cluster(), image, builds(), json!([])).await;
        assert_eq!(deleted, ["Deployment/site"]);
        assert_eq!(
            warnings,
            json!([{"type": "stays", "object": {"kind": "Build", "name": "nightly"},
                "reason": "repositoryOnly"},
                {"type": "stays", "object": {"kind": "Build", "name": "site"},
                "reason": "notSelected"}])
        );
    }

    #[tokio::test]
    async fn a_repository_match_goes_only_when_selected() {
        let builds = vec![build_named("nightly", "nightly", &json!({}))];
        let (warnings, deleted) =
            deletion_with(cluster(), IMAGE, builds.clone(), Value::Null).await;
        assert_eq!(deleted, ["Deployment/site"]);
        assert_eq!(
            warnings,
            json!([{"type":"stays","object":{"kind":"Build","name":"nightly"},"reason":"repositoryOnly"}])
        );
        let (_, deleted) = deletion_with(
            cluster(),
            IMAGE,
            builds,
            json!([{"kind":"Build","name":"nightly"}]),
        )
        .await;
        assert_eq!(deleted, ["Deployment/site", "Build/nightly"]);
    }

    /// Given a Build without Zeabur's label whose newest image `site` runs, when `site` is
    /// deleted, then the review offers the Build and does not choose it.
    #[tokio::test]
    async fn a_build_someone_else_made_is_offered_and_not_chosen() {
        let builds = vec![build_named("web", "v2", &json!({}))];
        let image = "zot.zot.svc:5000/shop/site:v2@sha256:abc";
        let (warnings, deleted) = deletion_with(cluster(), image, builds, Value::Null).await;
        assert_eq!(deleted, ["Deployment/site"]);
        assert_eq!(
            warnings,
            json!([{"type": "stays", "object": {"kind": "Build", "name": "web"},
                "reason": "notSelected"}])
        );
    }

    /// A build variable that reads the key of its name in Secret `secret`.
    fn build_variable(name: &str, secret: &str) -> Value {
        json!({"name": name, "valueFrom": {"secretKeyRef": {"name": secret, "key": name}}})
    }

    /// Each write of `planned`: what it does, to which object, and at which paths or keys.
    fn outline(planned: &Value) -> Vec<String> {
        let line = |object: &Value| {
            let write = &object["write"];
            let paths: Vec<String> = match write["type"].as_str().unwrap() {
                "patch" => {
                    let operations = write["operations"].as_array().unwrap().iter();
                    let edits = operations.filter(|o| o["op"] != "test");
                    edits
                        .map(|o| format!("{} {}", o["op"], o["path"]))
                        .collect()
                }
                "create" => {
                    let values = write["body"]["stringData"].as_object().unwrap();
                    values.keys().cloned().collect()
                }
                _ => Vec::new(),
            };
            let target = &object["target"];
            let line = format!(
                "{} {}/{} {}",
                write["type"],
                target["kind"],
                target["name"],
                paths.join(", ")
            );
            line.replace('"', "").trim_end().to_owned()
        };
        planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(line)
            .collect()
    }

    /// Given the Build `site` with variables `env`, a Build `other`, a Secret `site-build-env`
    /// labelled for the service `owner`, and a Deployment `site` that Helm manages.
    fn with_variables(env: Value, other: Value, owner: &str) -> MemoryCluster {
        let cluster = cluster();
        cluster.update(|s| {
            for (name, env) in [("site", env), ("other", other)] {
                let mut build = build();
                build["metadata"] = json!({"name": name, "namespace": "shop",
                    "resourceVersion": "4", "generation": 1});
                build["spec"]["env"] = env;
                s.dynamic.push(serde_json::from_value(build).unwrap());
            }
            let deployment = json!({"metadata": {"name": "site", "namespace": "shop",
                    "labels": {"app.kubernetes.io/managed-by": "Helm"},
                    "annotations": {"meta.helm.sh/release-name": "site"}},
                "spec": {"selector": {"matchLabels": {"app": "site"}},
                    "template": {"metadata": {"labels": {"app": "site"}},
                        "spec": {"containers": [{"name": "site", "image": IMAGE}]}}}});
            let secret = json!({"metadata": {"name": "site-build-env", "namespace": "shop",
                "resourceVersion": "5", "uid": "u-5", "labels": {"zeabur.com/service": owner}},
                "type": "Opaque"});
            let objects = s.objects.get_mut("shop").unwrap();
            objects
                .deployments
                .push(serde_json::from_value(deployment).unwrap());
            objects.secrets.push(zeabur_kube::SecretSummary {
                secret: serde_json::from_value(secret).unwrap(),
                key_count: 2,
            });
            let values = ["A", "B"].map(|key| (key.to_owned(), b"0ld-value".to_vec()));
            s.secret_values
                .insert("shop/site-build-env".to_owned(), values.into());
        });
        cluster
    }

    /// The Secrets of the project cannot be listed.
    fn deny_secrets(cluster: &MemoryCluster) {
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            objects.secrets.clear();
            objects.unreadable.push(zeabur_kube::Unreadable {
                request: Denied::new("list", "", "secrets", Some("shop"), None),
                status: Status::new(403, "Forbidden", "secrets is forbidden"),
            });
        });
    }

    async fn plan_options(cluster: &MemoryCluster, options: &Value) -> (StatusCode, Value) {
        plan_all_options(cluster, slice::from_ref(options)).await
    }

    /// Plans one `buildOptions` change of the Build `site` for each of `options`.
    async fn plan_all_options(cluster: &MemoryCluster, options: &[Value]) -> (StatusCode, Value) {
        let change = |options: &Value| {
            let mut change = json!({"op": "buildOptions", "build": "site"});
            let fields = change.as_object_mut().unwrap();
            fields.extend(options.as_object().unwrap().clone());
            change
        };
        let changes: Vec<Value> = options.iter().map(change).collect();
        let request = json!({"changes": changes});
        let path = "/api/v1/projects/shop/plan";
        send(&git_app(cluster), "POST", path, Some(&request)).await
    }

    fn set(name: &str) -> Value {
        json!({"op": "set", "name": name, "value": "n3w"})
    }

    fn remove(name: &str) -> Value {
        json!({"op": "remove", "name": name})
    }

    /// Variables `names` that read the Secret `site-build-env`.
    fn own(names: &[&str]) -> Value {
        names
            .iter()
            .map(|name| build_variable(name, "site-build-env"))
            .collect()
    }

    /// The values go in the Build's Secret, and a key goes when no Build reads it any more.
    #[tokio::test]
    async fn build_options_write_the_build_with_its_secret() {
        const PATCH: &str = "patch Secret/site-build-env";
        let new = format!("{PATCH} add /stringData");
        let cases = [
            (
                "the first variable",
                (json!([]), json!([])),
                json!({"env": [set("C")]}),
                vec!["patch Build/site add /spec/env", &new],
                json!([]),
            ),
            (
                "a new value",
                (own(&["A"]), json!([])),
                json!({"env": [set("A")]}),
                vec!["patch Build/site", &new],
                json!([]),
            ),
            (
                "one goes, one gets a new value",
                (own(&["A", "B"]), json!([])),
                json!({"env": [remove("B"), set("A")]}),
                vec![
                    "patch Build/site remove /spec/env/1",
                    "patch Secret/site-build-env add /stringData, remove /data/B",
                ],
                json!([{"reason": "deletesKeys"}]),
            ),
            (
                "the last one goes",
                (own(&["A"]), json!([])),
                json!({"env": [remove("A")]}),
                vec![
                    "patch Build/site remove /spec/env/0",
                    "delete Secret/site-build-env",
                ],
                json!([{"reason": "deletesKeys"}]),
            ),
            (
                "another takes the place of the last one",
                (own(&["A"]), json!([])),
                json!({"env": [remove("A"), set("C")]}),
                vec![
                    "patch Build/site remove /spec/env/0, add /spec/env",
                    "patch Secret/site-build-env add /stringData, remove /data/A",
                ],
                json!([{"reason": "deletesKeys"}]),
            ),
            (
                "another Build reads another key",
                (own(&["A"]), own(&["B"])),
                json!({"env": [remove("A")]}),
                vec![
                    "patch Build/site remove /spec/env/0",
                    "patch Secret/site-build-env remove /data/A",
                ],
                json!([{"reason": "deletesKeys"}]),
            ),
            (
                "another Build reads the same key",
                (own(&["A"]), own(&["A"])),
                json!({"env": [remove("A")]}),
                vec!["patch Build/site remove /spec/env/0"],
                json!([]),
            ),
            (
                "a value in the Build goes",
                (json!([{"name": "PLAIN", "value": "x"}]), json!([])),
                json!({"env": [remove("PLAIN")]}),
                vec!["patch Build/site remove /spec/env/0"],
                json!([]),
            ),
            (
                "only the method",
                (own(&["A"]), json!([])),
                json!({"method": "agent"}),
                vec!["patch Build/site replace /spec/builderRef"],
                json!([]),
            ),
        ];
        for (case, (env, other), options, writes, reasons) in cases {
            let cluster = with_variables(env, other, "site");
            let (status, planned) = plan_options(&cluster, &options).await;
            assert_eq!(status, StatusCode::OK, "{case}: {planned}");
            assert_eq!(outline(&planned), writes, "{case}");
            assert_eq!(planned["decision"]["reasons"], reasons, "{case}");
            assert!(!planned.to_string().contains("0ld-value"), "{case}");
        }
    }

    /// Several changes of one Build write what one change with all their edits writes.
    #[tokio::test]
    async fn several_build_options_write_each_object_once() {
        let env = |edits: Value| json!({"env": edits});
        let new = "patch Secret/site-build-env add /stringData";
        let cases = [
            (
                "two variables, no Secret yet",
                false,
                json!([]),
                [json!([set("C")]), json!([set("D")])],
                vec![
                    "patch Build/site add /spec/env, add /spec/env/-",
                    "create Secret/site-build-env C, D",
                ],
                json!({"C": "n3w", "D": "n3w"}),
            ),
            (
                "one set and removed, no Secret yet",
                false,
                json!([]),
                [json!([set("C")]), json!([remove("C")])],
                vec!["patch Build/site add /spec/env, remove /spec/env/0"],
                Value::Null,
            ),
            (
                "two variables",
                true,
                own(&["A"]),
                [json!([set("C")]), json!([set("D")])],
                vec!["patch Build/site add /spec/env/-, add /spec/env/-", new],
                json!({"C": "n3w", "D": "n3w"}),
            ),
            (
                "one set and removed",
                true,
                own(&["A"]),
                [json!([set("C")]), json!([remove("C")])],
                vec!["patch Build/site add /spec/env/-, remove /spec/env/1"],
                Value::Null,
            ),
            (
                "one set, then all removed",
                true,
                own(&["A"]),
                [json!([set("C")]), json!([remove("A"), remove("C")])],
                vec![
                    "patch Build/site add /spec/env/-, remove /spec/env/0, remove /spec/env/0",
                    "delete Secret/site-build-env",
                ],
                Value::Null,
            ),
            (
                "the last one removed, then another set",
                true,
                own(&["A"]),
                [json!([remove("A")]), json!([set("C")])],
                vec![
                    "patch Build/site remove /spec/env/0, add /spec/env",
                    "patch Secret/site-build-env add /stringData, remove /data/A",
                ],
                json!({"C": "n3w"}),
            ),
        ];
        for (case, exists, variables, edits, writes, values) in cases {
            let cluster = with_variables(variables, json!([]), "site");
            if !exists {
                cluster.update(|s| {
                    s.objects.get_mut("shop").unwrap().secrets.clear();
                    s.secret_values.remove("shop/site-build-env");
                });
            }
            let (status, planned) = plan_all_options(&cluster, &edits.map(env)).await;
            assert_eq!(status, StatusCode::OK, "{case}: {planned}");
            assert_eq!(outline(&planned), writes, "{case}");
            let secret = &planned["objects"][1]["write"];
            let operations = secret["operations"].as_array().into_iter().flatten();
            let patched = operations
                .filter(|o| o["path"] == "/stringData")
                .map(|o| &o["value"]);
            let created = Some(&secret["body"]["stringData"]);
            let written = patched.chain(created).next().unwrap();
            assert_eq!(*written, values, "{case}");
        }
    }

    /// A Build the plan creates reads the Secret too, before or after the change in the request.
    #[tokio::test]
    async fn a_value_a_new_build_reads_stays() {
        let mut copy = build();
        copy["metadata"] = json!({"name": "copy", "namespace": "shop"});
        copy["spec"]["env"] = own(&["A"]);
        let create = json!({"op": "create", "object": copy});
        let options = json!({"op": "buildOptions", "build": "site", "env": [remove("A")]});
        for changes in [
            json!([create.clone(), options.clone()]),
            json!([options, create]),
        ] {
            let cluster = with_variables(own(&["A"]), json!([]), "site");
            let path = "/api/v1/projects/shop/plan";
            let request = json!({"changes": changes});
            let (status, planned) = send(&git_app(&cluster), "POST", path, Some(&request)).await;
            assert_eq!(status, StatusCode::OK, "{planned}");
            let mut objects = planned["objects"].as_array().unwrap().iter();
            assert!(objects.all(|o| o["target"]["kind"] == "Build"), "{planned}");
        }
    }

    /// A build that starts in the same plan finds its variables in the Secret.
    #[tokio::test]
    async fn the_secret_of_a_build_is_written_before_a_build_starts() {
        let cluster = with_variables(json!([]), json!([]), "site");
        let request = json!({"changes": [
            {"op": "buildOptions", "build": "site", "env": [set("C")]},
            {"op": "rebuild", "build": "site"},
        ]});
        let path = "/api/v1/projects/shop/plan";
        let (status, planned) = send(&git_app(&cluster), "POST", path, Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let objects = planned["objects"].as_array().unwrap().iter();
        let kinds: Vec<&Value> = objects.map(|o| &o["target"]["kind"]).collect();
        assert_eq!(kinds, ["Build", "Secret", "BuildRun"]);
    }

    /// Without the right to list Secrets, what does not touch the Build's Secret still plans, and
    /// so does its first variable, which makes the Secret.
    #[tokio::test]
    async fn build_options_without_the_right_to_read_secrets() {
        let first = "create Secret/site-build-env C";
        for (env, options, writes) in [
            (
                own(&["A"]),
                json!({"contextDir": "web"}),
                Some(vec!["patch Build/site add /spec/source/contextDir"]),
            ),
            (
                json!([]),
                json!({"env": [set("C")]}),
                Some(vec!["patch Build/site add /spec/env", first]),
            ),
            (own(&["A"]), json!({"env": [set("A")]}), None),
            (own(&["A"]), json!({"env": [remove("A")]}), None),
        ] {
            let cluster = with_variables(env, json!([]), "site");
            deny_secrets(&cluster);
            let (status, answer) = plan_options(&cluster, &options).await;
            if let Some(writes) = writes {
                assert_eq!(status, StatusCode::OK, "{options}: {answer}");
                assert_eq!(outline(&answer), writes, "{options}");
            } else {
                assert_eq!(status, StatusCode::FORBIDDEN, "{options}: {answer}");
                assert_eq!(answer["denied"]["resource"], "secrets", "{options}");
            }
        }
    }

    #[tokio::test]
    async fn build_variables_leave_the_secret_of_another_service() {
        let cluster = with_variables(json!([]), json!([]), "other");
        let (status, refused) = plan_options(&cluster, &json!({"env": [set("A")]})).await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
        assert_eq!(refused["kind"], "already-exists");
    }

    /// The Build `site` with the variables A and B in its Secret.
    pub(crate) fn with_build_variables() -> MemoryCluster {
        with_variables(own(&["A", "B"]), json!([]), "site")
    }

    /// `site`, which waits for its first image, and two builds that could make it.
    pub(crate) fn with_two_builds() -> MemoryCluster {
        let cluster = cluster();
        waiting_service(&cluster, Some("Failed"));
        cluster.update(|s| {
            s.dynamic
                .push(serde_json::from_value(build_named("nightly", "n1", &json!({}))).unwrap());
        });
        cluster
    }

    fn waiting_service(cluster: &MemoryCluster, run_phase: Option<&str>) {
        waiting_service_with(cluster, run_phase, None);
    }

    fn waiting_service_with(
        cluster: &MemoryCluster,
        run_phase: Option<&str>,
        build_status: Option<&Value>,
    ) {
        let deployment: Deployment = serde_json::from_value(json!({
            "metadata": {"name": "site", "namespace": "shop", "labels": {"app": "site"},
                         "annotations": {"keel.sh/policy": "force"}},
            "spec": {"selector": {"matchLabels": {"app": "site"}},
                     "template": {"metadata": {"labels": {"app": "site"}},
                                  "spec": {"containers": [{"name": "site", "image": IMAGE}]}}}
        }))
        .unwrap();
        let pod: Pod = serde_json::from_value(json!({
            "metadata": {"name": "site-1", "namespace": "shop", "labels": {"app": "site"}},
            "spec": {"containers": [{"name": "site", "image": IMAGE}]},
            "status": {"phase": "Pending", "containerStatuses": [{
                "name": "site", "image": IMAGE, "imageID": "", "ready": false, "restartCount": 0,
                "state": {"waiting": {"reason": "ImagePullBackOff",
                                      "message": "Back-off pulling image"}}}]}
        }))
        .unwrap();
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            objects.deployments.push(deployment);
            objects.pods.push(pod);
            let mut build = build();
            build["metadata"]["namespace"] = json!("shop");
            if run_phase == Some("Failed") {
                build["status"] = json!({"conditions": [{"type": "Ready", "status": "False",
                    "reason": "BuildFailed", "lastTransitionTime": "2026-10-23T08:00:00Z"}]});
            }
            if let Some(status) = build_status {
                build["status"] = status.clone();
            }
            s.dynamic.push(serde_json::from_value(build).unwrap());
            if let Some(phase) = run_phase {
                s.dynamic.push(
                    serde_json::from_value(json!({
                        "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "BuildRun",
                        "metadata": {"name": "site-x1", "namespace": "shop",
                            "creationTimestamp": "2026-10-23T08:00:00Z"},
                        "spec": {"buildRef": "site",
                            "revision": "1ce75d01b6978863647da42557a707a479da3a51"},
                        "status": {"phase": phase}
                    }))
                    .unwrap(),
                );
            }
        });
    }

    async fn site(cluster: &MemoryCluster) -> Value {
        let (status, document) = send(
            &crate::support::fixed_app(cluster),
            "GET",
            "/api/v1/projects/shop",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{document}");
        document["services"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == "site")
            .cloned()
            .unwrap()
    }

    async fn build_views(cluster: &MemoryCluster, code: Option<u64>) -> Value {
        let api = app(cluster);
        let mut builds = Value::Null;
        for path in ["builds", ""] {
            let url = format!("/api/v1/projects/shop/{path}");
            let (status, doc) = send(&api, "GET", url.trim_end_matches('/'), None).await;
            assert_eq!(status, StatusCode::OK, "{doc}");
            // The builds answer says it in place of the list; the others beside what they show.
            let error = if path == "builds" {
                &doc["runs"]["error"]
            } else {
                &doc["errors"][0]
            };
            assert_eq!(error["code"].as_u64(), code, "{doc}");
            if code.is_some() {
                assert_eq!(error["details"]["kind"], "buildruns");
            }
            if path == "builds" {
                builds = doc;
            } else if code.is_some() {
                let service = &doc["services"][0];
                assert_eq!(service["name"], "site", "{doc}");
                assert_ne!(service["status"]["word"], "building");
                assert_ne!(service["status"]["reason"], "BuildFailed");
            }
        }
        builds
    }

    #[tokio::test]
    async fn unreadable_runs_do_not_revive_a_previous_memory_failure() {
        let cluster = cluster();
        let status = json!({"conditions": [{"type": "BuilderReady", "status": "False",
            "reason": "OutOfMemory", "lastTransitionTime": "2026-10-23T08:00:00Z"}]});
        waiting_service_with(&cluster, Some("Building"), Some(&status));
        let initial = build_views(&cluster, None).await;
        assert!(initial["builds"][0]["problem"].is_null());
        assert_eq!(initial["builds"][0]["outOfMemory"], false);
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("buildruns.builder.zeabur.com".to_owned());
        });
        let refused = build_views(&cluster, Some(403)).await;
        assert_eq!(refused["builds"][0]["outOfMemory"], false);
    }

    #[tokio::test]
    async fn refused_builds_leave_their_runs_readable() {
        let cluster = cluster();
        waiting_service(&cluster, Some("Building"));
        let api = app(&cluster);
        let builds = async || {
            send(&api, "GET", "/api/v1/projects/shop/builds", None)
                .await
                .1
        };
        let runs = builds().await["runs"].clone();
        assert_eq!(runs["items"][0]["name"], "site-x1");
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("builds.builder.zeabur.com".to_owned());
        });
        let refused = builds().await;
        assert_eq!(refused["error"]["denied"]["resource"], "builds");
        assert_eq!(refused["runs"], runs);
    }

    #[tokio::test]
    async fn build_relist_distinguishes_incomplete_history_from_an_empty_list() {
        let cluster = cluster();
        waiting_service(&cluster, Some("Building"));
        let initial = build_views(&cluster, None).await;
        assert_eq!(initial["runs"]["items"][0]["name"], "site-x1");
        let key = "buildruns.builder.zeabur.com";
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert(key.to_owned());
        });
        let refused = build_views(&cluster, Some(403)).await;
        assert_eq!(refused["builds"][0]["name"], "site");
        cluster.update(|s| {
            s.forbidden_in_namespaces.remove(key);
        });
        assert_eq!(build_views(&cluster, None).await["runs"], initial["runs"]);
        cluster.update(|s| s.dynamic.last_mut().unwrap().data["spec"] = json!({}));
        build_views(&cluster, Some(422)).await;
        cluster.update(|s| {
            s.dynamic.pop();
        });
        let empty = build_views(&cluster, None).await;
        assert_eq!(empty["runs"]["items"], json!([]));
        assert_eq!(empty["building"], true);
        let (_, document) = send(&app(&cluster), "GET", "/api/v1/projects/shop", None).await;
        assert_eq!(document["inProgress"], true);
        assert_eq!(site(&cluster).await["status"]["word"], "building");
    }

    /// Before its first image, a service built from Git is building, with nothing else diagnosed;
    /// when the build fails, the service fails with the build.
    #[tokio::test]
    async fn a_service_waiting_for_its_first_image_is_building_or_failed_with_the_build() {
        let cluster = cluster();
        waiting_service(&cluster, Some("Building"));
        let service = site(&cluster).await;
        assert_eq!(service["status"]["word"], "building", "{service}");
        assert_eq!(service["status"]["health"], "progress");
        assert_eq!(service["diagnoses"], json!([]), "{service}");

        let cluster = cluster_failed();
        let service = site(&cluster).await;
        assert_eq!(service["status"]["word"], "failed", "{service}");
        assert_eq!(service["status"]["reason"], "BuildFailed");
    }

    /// A service whose folder nobody has uploaded waits for the upload; it is not building.
    #[tokio::test]
    async fn a_service_waiting_for_its_upload_is_not_building() {
        let cluster = cluster();
        waiting_service_with(
            &cluster,
            None,
            Some(&json!({"conditions": [
                    {"type": "SourceReady", "status": "False", "reason": "WaitingForUpload",
                        "lastTransitionTime": "2026-10-23T08:00:00Z"},
                    {"type": "Ready", "status": "False", "reason": "NotBuilt",
                        "lastTransitionTime": "2026-10-23T08:00:00Z"}]})),
        );
        cluster.update(|s| {
            let build = s.dynamic.last_mut().unwrap();
            build.data["spec"]["source"] = json!({"type": "archive"});
        });
        let service = site(&cluster).await;
        assert_eq!(service["status"]["word"], "waitingUpload", "{service}");
        assert_eq!(build_views(&cluster, None).await["building"], false);
        assert_eq!(service["diagnoses"], json!([]), "{service}");
    }

    #[tokio::test]
    async fn a_retry_reports_its_own_failure_in_both_views() {
        let cluster = cluster();
        waiting_service_with(
            &cluster,
            Some("Failed"),
            Some(&source_not_ready("OutOfMemory", "2026-10-22T08:00:00Z")),
        );
        cluster.update(|s| {
            s.dynamic.last_mut().unwrap().data["status"] = json!({"phase":"Failed","reason":"PlanFailed","message":"provider refused the key"});
        });
        let builds = build_views(&cluster, None).await;
        let service = site(&cluster).await;
        assert_eq!(
            service["diagnoses"][0]["why"]["key"], "diagnosis.buildFailed.why.message",
            "{service}"
        );
        assert_eq!(builds["builds"][0]["outOfMemory"], false);
        assert_eq!(builds["builds"][0]["currentRun"], "site-x1");
        assert_eq!(
            builds["builds"][0]["problem"]["message"],
            "provider refused the key"
        );
        assert_eq!(
            service["diagnoses"][0]["why"]["params"]["message"],
            builds["builds"][0]["problem"]["message"]
        );
    }

    fn cluster_failed() -> MemoryCluster {
        let cluster = cluster();
        waiting_service(&cluster, Some("Failed"));
        cluster
    }

    fn source_not_ready(reason: &str, since: &str) -> Value {
        json!({"conditions": [
            {"type": "BuilderReady", "status": "True", "reason": "Found",
                "lastTransitionTime": "2026-10-23T08:00:00Z"},
            {"type": "SourceReady", "status": "False", "reason": reason,
                "message": "no branch or tag `main`", "lastTransitionTime": since},
            {"type": "Ready", "status": "Unknown", "reason": "NotBuilt",
                "lastTransitionTime": "2026-10-23T08:00:00Z"}]})
    }

    /// A ref that cannot be resolved never builds: the service fails with the build at once, and
    /// the Builds answer carries the controller's message. A timeout waits a few minutes first.
    #[tokio::test]
    async fn a_source_that_cannot_be_resolved_fails_the_service() {
        let missing = cluster();
        waiting_service_with(
            &missing,
            None,
            Some(&source_not_ready("RefNotFound", "2026-10-23T08:00:00Z")),
        );
        let service = site(&missing).await;
        assert_eq!(service["status"]["word"], "failed", "{service}");
        assert_eq!(service["status"]["health"], "fail");
        assert_eq!(service["status"]["reason"], "BuildFailed");
        let failed = &service["diagnoses"][0];
        assert_eq!(failed["kind"], "buildFailed", "{service}");
        assert_eq!(failed["cause"]["params"]["serving"], "false");
        assert_eq!(
            failed["why"]["params"]["message"],
            "no branch or tag `main`"
        );
        assert_eq!(failed["remedy"], "readBuild");
        let (status, builds) =
            send(&app(&missing), "GET", "/api/v1/projects/shop/builds", None).await;
        assert_eq!(status, StatusCode::OK, "{builds}");
        assert_eq!(builds["builds"][0]["problem"]["condition"], "SourceReady");
        assert_eq!(builds["builds"][0]["problem"]["reason"], "RefNotFound");
        assert_eq!(
            builds["builds"][0]["problem"]["message"],
            "no branch or tag `main`"
        );
        assert_eq!(builds["builds"][0]["problem"]["lasting"], true);

        let slow = cluster();
        let now = crate::support::now().to_string();
        waiting_service_with(&slow, None, Some(&source_not_ready("ResolveFailed", &now)));
        let service = site(&slow).await;
        assert_eq!(service["status"]["word"], "building", "{service}");
    }

    const BUILT: &str = "zot.zot.svc:5000/shop/site:main-1-abc@sha256:00";

    fn running(problem: Option<(&str, &str)>) -> MemoryCluster {
        let cluster = cluster();
        let deployment: Deployment = serde_json::from_value(json!({
            "metadata": {"name": "site", "namespace": "shop", "labels": {"app": "site"}},
            "spec": {"replicas": 1, "selector": {"matchLabels": {"app": "site"}},
                     "template": {"metadata": {"labels": {"app": "site"}},
                                  "spec": {"containers": [{"name": "site", "image": BUILT}]}}},
            "status": {"replicas": 1, "readyReplicas": 1, "availableReplicas": 1,
                       "updatedReplicas": 1,
                       "conditions": [{"type": "Available", "status": "True"}]}
        }))
        .unwrap();
        let pod: Pod = serde_json::from_value(json!({
            "metadata": {"name": "site-1", "namespace": "shop", "labels": {"app": "site"}},
            "spec": {"containers": [{"name": "site", "image": BUILT}]},
            "status": {"phase": "Running", "conditions": [{"type": "Ready", "status": "True"}],
                "containerStatuses": [{"name": "site", "image": BUILT, "imageID": "",
                    "ready": true, "restartCount": 0,
                    "state": {"running": {"startedAt": "2026-10-23T08:00:00Z"}}}]}
        }))
        .unwrap();
        let mut conditions = vec![
            json!({"type": "Ready", "status": "True", "reason": "Succeeded",
                    "lastTransitionTime": "2026-10-23T08:00:00Z"}),
        ];
        if let Some((reason, since)) = problem {
            conditions.push(
                json!({"type": "SourceReady", "status": "False", "reason": reason,
                    "message": "github.com refused the key for `git`",
                    "lastTransitionTime": since}),
            );
        }
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            objects.deployments.push(deployment);
            objects.pods.push(pod);
            let mut build = build();
            build["metadata"]["namespace"] = json!("shop");
            build["status"] = json!({"lastSuccessfulRun": {"name": "r", "image": BUILT}, "conditions": conditions});
            s.dynamic.push(serde_json::from_value(build).unwrap());
        });
        cluster
    }

    #[tokio::test]
    async fn tied_runs_use_the_builders_order_for_history_and_diagnosis() {
        fn attempt(
            build: &str,
            name: &str,
            second: &str,
            failed: bool,
        ) -> zeabur_kube::DynamicObject {
            let status = if failed {
                json!({"phase":"Failed","reason":"OutOfMemory"})
            } else {
                json!({"phase":"Succeeded"})
            };
            serde_json::from_value(json!({
                "apiVersion":"builder.zeabur.com/v1alpha1","kind":"BuildRun",
                "metadata":{"name":name,"namespace":"shop","creationTimestamp":format!("2026-10-22T01:00:{second}Z")},
                "spec":{"buildRef":build,"revision":"1ce75d01b6978863647da42557a707a479da3a51"},
                "status":status
            })).unwrap()
        }
        for failed in [true, false] {
            let mut runs = [
                attempt("site", "site-z", "00", true),
                attempt("site", "site-a", "01", !failed),
                attempt("site", "site-b", "01", failed),
                attempt("other", "other-x", "02", false),
            ];
            for _ in 0..2 {
                let cluster = running(None);
                cluster.update(|s| s.dynamic.extend(runs.clone()));
                let (status, doc) =
                    send(&app(&cluster), "GET", "/api/v1/projects/shop/builds", None).await;
                assert_eq!(status, StatusCode::OK, "{doc}");
                let names = doc["runs"]["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| r["name"].as_str().unwrap())
                    .collect::<Vec<_>>();
                assert_eq!(names, ["other-x", "site-b", "site-a", "site-z"]);
                assert_eq!(doc["builds"][0]["outOfMemory"], failed);
                assert_eq!(doc["builds"][0]["latestImage"], BUILT);
                let service = site(&cluster).await;
                assert_eq!(
                    service["status"]["health"],
                    if failed { "warn" } else { "ok" }
                );
                runs.reverse();
            }
        }
    }

    /// A service that runs its built image warns of the build once the source cannot be read, such
    /// as a deploy key taken off the repository, as its replicas still serve; a timeout that may
    /// clear by itself changes nothing yet.
    #[tokio::test]
    async fn a_running_service_whose_source_fails_warns_of_the_build() {
        let service = site(&running(None)).await;
        assert_eq!(service["status"]["health"], "ok", "{service}");

        let refused = site(&running(Some(("AuthFailed", "2026-10-23T08:00:00Z")))).await;
        assert_eq!(refused["status"]["health"], "warn", "{refused}");
        assert_eq!(refused["status"]["reason"], "BuildFailed");
        assert_eq!(refused["status"]["word"], "rolloutStuck");
        assert_eq!(refused["diagnoses"][0]["kind"], "buildFailed", "{refused}");
        assert_eq!(
            refused["diagnoses"][0]["cause"]["params"]["serving"],
            "true"
        );

        let now = crate::support::now().to_string();
        let slow = site(&running(Some(("ResolveFailed", &now)))).await;
        assert_eq!(slow["status"]["health"], "ok", "{slow}");
    }

    /// When the host refuses a key, the person can see its public half again, read through the
    /// `Build` from its Secret as them; a `Build` read with a token says so.
    #[tokio::test]
    async fn a_deploy_key_shows_its_public_half_again() {
        let cluster = cluster();
        let key = zeabur_core::ssh::deploy_key("zeabur shop").unwrap();
        cluster.update(|s| {
            s.secret_values.insert(
                "shop/site-git".to_owned(),
                BTreeMap::from([(
                    "ssh-privatekey".to_owned(),
                    key.private.clone().into_bytes(),
                )]),
            );
            s.secret_values.insert(
                "shop/blog-git".to_owned(),
                BTreeMap::from([("password".to_owned(), b"t".to_vec())]),
            );
            for (name, credentials) in [("site", "site-git"), ("blog", "blog-git"), ("docs", "")] {
                let mut build = json!({"apiVersion": "builder.zeabur.com/v1alpha1",
                    "kind": "Build",
                    "metadata": {"name": name, "namespace": "shop"},
                    "spec": {"builderRef": "dockerfile",
                             "source": {"type": "git", "git": {"url": "https://github.com/acme/site.git",
                                                "ref": "main"}},
                             "output": {"image": "zot.zot.svc:5000/shop/site"}}});
                if !credentials.is_empty() {
                    build["spec"]["source"]["git"]["credentialsRef"] = json!({"name": credentials});
                }
                s.dynamic.push(serde_json::from_value(build).unwrap());
            }
        });
        let app = app(&cluster);
        let reveal = |build: &str| format!("/api/v1/projects/shop/builds/{build}/deploy-key");
        let (status, answer) = send(&app, "POST", &reveal("site"), None).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert!(
            key.public
                .starts_with(answer["publicKey"].as_str().unwrap())
        );
        assert!(!answer.to_string().contains("PRIVATE"));
        for build in ["blog", "docs"] {
            let (status, _) = send(&app, "POST", &reveal(build), None).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{build}");
        }
    }

    #[tokio::test]
    async fn unread_runs_leave_a_digest_undecided() {
        let cluster = running(None);
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("buildruns.builder.zeabur.com".into());
        });
        let path = "/buildSources/site/build";
        assert_eq!(site(&cluster).await.pointer(path), Some(&json!("site")));
        cluster.update(|s| {
            s.dynamic
                .push(serde_json::from_value(build_named("nightly", "n1", &json!({}))).unwrap());
        });
        assert_eq!(site(&cluster).await.pointer(path), Some(&Value::Null));
        cluster.update(|s| {
            s.objects.get_mut("shop").unwrap().deployments[0]
                .metadata
                .resource_version = Some("1".into());
            s.dynamic[0].metadata.resource_version = Some("2".into());
        });
        let request = json!({"changes":[{"op":"delete","name":"site","owned":true,
            "resource":{"group":"apps","version":"v1","resource":"deployments"}}]});
        let (status, planned) = send(
            &git_app(&cluster),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&request),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let warnings = planned.get("warnings").and_then(Value::as_array).unwrap();
        assert!(
            warnings.contains(
                &json!({"type":"stays", "object":{"kind":"Build","name":"site"},
            "reason":"repositoryOnly"})
            ),
            "{warnings:?}"
        );

        cluster.update(|s| {
            let deployment = &mut s.objects.get_mut("shop").unwrap().deployments[0];
            deployment.metadata.annotations = Some(BTreeMap::from([(
                "zeabur.com/builds".into(),
                json!({"site":"nightly"}).to_string(),
            )]));
        });
        assert_eq!(site(&cluster).await.pointer(path), Some(&json!("nightly")));
    }

    #[tokio::test]
    async fn a_failed_first_build_warns_while_pods_serve() {
        let cluster = running(Some(("AuthFailed", "2026-10-23T08:00:00Z")));
        cluster.update(|s| {
            s.dynamic[0]
                .data
                .pointer_mut("/status")
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove("lastSuccessfulRun");
        });
        let service = site(&cluster).await;
        assert_eq!(service.pointer("/status/health"), Some(&json!("warn")));
        assert_eq!(
            service.pointer("/status/reason"),
            Some(&json!("BuildFailed"))
        );
        assert_eq!(
            service.pointer("/diagnoses/0/kind"),
            Some(&json!("buildFailed"))
        );
    }

    #[tokio::test]
    async fn waiting_for_an_upload_leaves_running_pods_alone() {
        let cluster = running(None);
        let before = site(&cluster).await;
        cluster.update(|s| {
            let build = &mut s.dynamic[0].data;
            build.as_object_mut().unwrap().remove("status");
            *build.pointer_mut("/spec/source").unwrap() = json!({"type":"archive"});
        });
        assert_eq!(site(&cluster).await.get("status"), before.get("status"));
    }

    #[tokio::test]
    async fn another_image_keeps_its_pull_diagnosis() {
        let cluster = cluster();
        waiting_service(&cluster, None);
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            let template = &mut objects.deployments[0].spec.as_mut().unwrap().template;
            template.spec.as_mut().unwrap().containers[0].image = Some(BUILT.into());
            objects.pods[0].spec.as_mut().unwrap().containers[0].image = Some(BUILT.into());
            objects.deployments[0].metadata.uid = Some("site".into());
            objects.replica_sets.push(
                serde_json::from_value(json!({
                    "name":"rs","uid":"rs","ownerReferences":[{"apiVersion":"apps/v1",
                        "kind":"Deployment","name":"site","uid":"site","controller":true}]
                }))
                .unwrap(),
            );
            objects.pods[0].metadata.owner_references = Some(serde_json::from_value(json!([{
                "apiVersion":"apps/v1","kind":"ReplicaSet","name":"rs","uid":"rs","controller":true
            }])).unwrap());
        });
        let service = site(&cluster).await;
        assert!(service.pointer("/diagnoses/0").is_some(), "{service}");
        assert_ne!(service.pointer("/status/word"), Some(&json!("building")));
    }

    #[tokio::test]
    async fn a_first_choice_cannot_overwrite_another() {
        for empty in [true, false] {
            let cluster = cluster();
            waiting_service(&cluster, None);
            cluster.update(|s| {
                let meta = &mut s.objects.get_mut("shop").unwrap().deployments[0].metadata;
                meta.resource_version = Some("7".into());
                meta.generation = Some(1);
                if empty {
                    meta.annotations = None;
                }
                s.dynamic.push(
                    serde_json::from_value(build_named("nightly", "n1", &json!({}))).unwrap(),
                );
            });
            let app = git_app(&cluster);
            let changes = json!([{"op":"chooseBuild","workload":{"kind":"Deployment","name":"site"},
                "container":"site","build":"nightly"}]);
            let (status, plan) = send(
                &app,
                "POST",
                "/api/v1/projects/shop/plan",
                Some(&json!({"changes":changes})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{plan}");
            cluster.update(|s| {
                let meta = &mut s.objects.get_mut("shop").unwrap().deployments[0].metadata;
                meta.resource_version = Some("8".into());
                meta.annotations.get_or_insert_default().insert(
                    "zeabur.com/builds".into(),
                    json!({"site":"site"}).to_string(),
                );
            });
            let (status, problem) = send(
                &app,
                "POST",
                "/api/v1/projects/shop/apply",
                Some(&apply_body(&changes, &plan)),
            )
            .await;
            assert_eq!(status, StatusCode::CONFLICT, "{problem}");
            assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());
        }
    }

    #[tokio::test]
    async fn a_refused_choice_starts_no_build() {
        let cluster = with_two_builds();
        let before = site(&cluster).await;
        assert_eq!(
            before["buildSources"]["site"]["candidates"],
            json!(["nightly", "site"])
        );
        assert_ne!(before["status"]["reason"], "BuildFailed");
        let app = git_app(&cluster);
        let changes = json!([
            {"op":"chooseBuild","workload":{"kind":"Deployment","name":"site"},"container":"site","build":"nightly"},
            {"op":"rebuild","build":"nightly"}
        ]);
        let (status, plan) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes":changes})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let first = &plan["objects"][0];
        assert_eq!(first["target"]["kind"], "Deployment");
        assert_eq!(
            first["before"]["spec"]["template"],
            first["after"]["spec"]["template"]
        );
        assert_eq!(
            first["after"]["metadata"]["annotations"]["zeabur.com/builds"],
            json!({"site":"nightly"}).to_string()
        );
        cluster.update(|s| {
            s.forbidden_writes.insert("Deployment/site".to_owned());
        });
        let (status, problem) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&changes, &plan)),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());
        cluster.update(|s| s.forbidden_writes.clear());
        plan_and_apply(&app, changes).await;
        assert_eq!(
            site(&cluster).await["buildSources"]["site"]["build"],
            "nightly"
        );
    }

    /// Stopping a service's build is one change: the plan reads the project's Builds, deletes the
    /// service's and turns Keel off, since no other Build makes its images.
    #[tokio::test]
    async fn stopping_a_build_reads_every_build_and_turns_keel_off() {
        let cluster = cluster();
        waiting_service(&cluster, None);
        cluster.update(|s| {
            let deployments = &mut s.objects.get_mut("shop").unwrap().deployments;
            let mut other = deployments[0].clone();
            other.metadata.name = Some("worker".into());
            deployments.push(other);
            for object in &mut s.dynamic {
                object.metadata.resource_version = Some("7".to_owned());
            }
        });
        let request = json!({"changes": [
            {"op": "removeBuild", "workload": {"kind": "Deployment", "name": "site"}}
        ]});
        let (status, planned) = send(
            &git_app(&cluster),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&request),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert!(
            planned["impact"]
                .as_array()
                .unwrap()
                .contains(&json!({"kind":"Deployment","name":"worker"}))
        );
        assert!(
            !planned["objects"]
                .as_array()
                .unwrap()
                .iter()
                .any(|o| o["target"]["name"] == "worker")
        );
        let writes: Vec<(&str, &str)> = planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| {
                (
                    o["target"]["kind"].as_str().unwrap(),
                    o["write"]["type"].as_str().unwrap(),
                )
            })
            .collect();
        assert!(writes.contains(&("Build", "delete")), "{writes:?}");
        assert!(writes.contains(&("Deployment", "patch")), "{writes:?}");
    }
}
