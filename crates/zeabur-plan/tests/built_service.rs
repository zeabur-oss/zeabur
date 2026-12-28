//! A service from an uploaded folder or a Git repository is one change that makes the `Build` and
//! the objects of the service that runs what it builds, the same for the web interface and
//! `zeaburctl up`. A running service is given a `Build`, has its `Build` changed, or stops
//! building with one change each.
//!
//! Every `Build` Zeabur writes fits the CRD of the Zeabur Builder release in
//! `xtask/pins/zeabur-builder`, the release of the `zeabur-builder-api` crate it writes with.
//! `scripts/builder-crds.sh` copies that CRD next to this file; a pin without its copy fails here,
//! so a Builder release that changes the `Build` fails the pull request that moves the pin.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::{Value, json};
    use zeabur_graph::Snapshot;
    use zeabur_model::{PodSecurityLevel, WorkloadKind, WorkloadRef};
    use zeabur_plan::builds::builds;
    use zeabur_plan::{
        BuildInput, BuildMethod, BuildOptionsChange, BuildSource, BuiltServiceChange, Change,
        ClusterInputs, FILLED_AT_APPLY, Fetched, Fill, GitAccess, Input, NameValue, Plan,
        PlanError, PlanRequest, PlanSettings, Reads, ServedKind, SetBuildChange, Write, plan,
    };

    /// The CRDs of the pinned Zeabur Builder, with the release they come from on the first line.
    const CRDS: &str = include_str!("zeabur-builder-crds.yaml");
    const PIN: &str = include_str!("../../../xtask/pins/zeabur-builder");

    /// The schema of a `Build`'s `spec` in the pinned CRDs.
    fn spec_schema() -> Value {
        let crds: Vec<Value> = serde_saphyr::from_multiple(CRDS).unwrap();
        let build = crds
            .into_iter()
            .find(|crd| crd["spec"]["names"]["kind"] == "Build")
            .unwrap();
        let version = build["spec"]["versions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == "v1alpha1")
            .unwrap();
        version["schema"]["openAPIV3Schema"]["properties"]["spec"].clone()
    }

    /// Where `value` breaks `schema`, a structural `openAPIV3Schema` node: its type, required and
    /// unknown fields (which the API server would drop), enums, lengths, patterns, minimums and
    /// items. CEL rules (`x-kubernetes-validations`) are not checked.
    fn breaks(value: &Value, schema: &Value, at: &str, out: &mut Vec<String>) {
        if value.is_null() && schema["nullable"] == true {
            return;
        }
        let kind = schema["type"].as_str().unwrap_or_default();
        let fits = match kind {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "integer" => value.is_i64() || value.is_u64(),
            "number" => value.is_number(),
            "boolean" => value.is_boolean(),
            _ => true,
        };
        if !fits {
            out.push(format!("{at}: not a {kind}"));
            return;
        }
        if let Some(allowed) = schema["enum"].as_array()
            && !allowed.contains(value)
        {
            out.push(format!("{at}: {value} is not one of {allowed:?}"));
        }
        if let Some(text) = value.as_str() {
            let length = text.chars().count();
            if schema["maxLength"]
                .as_u64()
                .is_some_and(|max| length as u64 > max)
                || schema["minLength"]
                    .as_u64()
                    .is_some_and(|min| (length as u64) < min)
            {
                out.push(format!("{at}: length {length} is out of range"));
            }
            if let Some(pattern) = schema["pattern"].as_str()
                && !regex::Regex::new(pattern).unwrap().is_match(text)
            {
                out.push(format!("{at}: {text:?} does not match {pattern}"));
            }
        }
        if let (Some(number), Some(min)) = (value.as_f64(), schema["minimum"].as_f64())
            && number < min
        {
            out.push(format!("{at}: {number} is below {min}"));
        }
        if let Some(items) = value.as_array() {
            if schema["maxItems"]
                .as_u64()
                .is_some_and(|max| items.len() as u64 > max)
            {
                out.push(format!("{at}: more than {} items", schema["maxItems"]));
            }
            for (index, item) in items.iter().enumerate() {
                breaks(item, &schema["items"], &format!("{at}[{index}]"), out);
            }
        }
        if let Some(fields) = value.as_object() {
            for required in schema["required"].as_array().into_iter().flatten() {
                let name = required.as_str().unwrap();
                if !fields.contains_key(name) {
                    out.push(format!("{at}.{name}: Required value"));
                }
            }
            for (name, field) in fields {
                let at = format!("{at}.{name}");
                if let Some(property) = schema["properties"].get(name) {
                    breaks(field, property, &at, out);
                } else if schema["additionalProperties"].is_object() {
                    breaks(field, &schema["additionalProperties"], &at, out);
                } else if schema["x-kubernetes-preserve-unknown-fields"] != true {
                    out.push(format!("{at}: unknown field"));
                }
            }
        }
    }

    /// `build` fits the pinned Builder's CRD.
    fn fits_the_crd(build: &Value) {
        let mut out = Vec::new();
        breaks(&build["spec"], &spec_schema(), "spec", &mut out);
        assert!(out.is_empty(), "{out:#?}\n{build:#}");
    }

    /// Build options on `build` as a Build Zeabur Builder serves, applied to it.
    fn with_options(build: &Value, change: BuildOptionsChange) -> Value {
        let snapshot = Snapshot {
            namespace: "shop".to_owned(),
            ..Snapshot::default()
        };
        let mut served = build.clone();
        served["metadata"]["generation"] = json!(1);
        let objects = [Fetched {
            resource: builds(),
            name: served["metadata"]["name"].as_str().unwrap().to_owned(),
            object: served.clone(),
        }];
        let kinds = [kind("builder.zeabur.com", "Build", "builds")];
        let planned = plan(
            Input {
                reads: &Reads {
                    objects: &objects,
                    ..Reads::default()
                },
                cluster: ClusterInputs {
                    kinds: &kinds,
                    ..ClusterInputs::default()
                },
                ..Input::new(&snapshot, "2026-10-23T00:00:00Z")
            },
            &PlanRequest {
                changes: vec![Change::BuildOptions(change)],
            },
        )
        .unwrap();
        let Write::Patch { operations, .. } = &planned.objects[0].write else {
            panic!("build options patch the Build");
        };
        let patch: json_patch::Patch = serde_json::from_value(json!(operations)).unwrap();
        json_patch::patch(&mut served, &patch).unwrap();
        served
    }

    /// The copied CRDs are the pinned release's.
    #[test]
    fn the_crds_are_the_pinned_builders() {
        let first = CRDS.lines().next().unwrap();
        assert!(
            first.starts_with(&format!("# zeabur-oss/builder {} ", PIN.trim())),
            "{first:?} is not the CRD of the pinned Zeabur Builder {}: run scripts/builder-crds.sh",
            PIN.trim()
        );
    }

    /// Zeabur reads and writes Zeabur Builder's objects with `zeabur-builder-api` at the pinned
    /// release, the one the cluster tests install.
    #[test]
    fn builder_api_matches_the_pin() {
        let lock = include_str!("../../../Cargo.lock");
        let tag = lock
            .lines()
            .find_map(|line| {
                line.strip_prefix("source = \"git+https://github.com/zeabur-oss/builder?tag=")
            })
            .and_then(|rest| rest.split_once('#'))
            .map(|(tag, _)| tag);
        assert_eq!(
            tag,
            Some(PIN.trim()),
            "move zeabur-builder-api in Cargo.toml and xtask/pins/zeabur-builder together"
        );
    }

    /// The check finds the shape Zeabur Builder v0.2.4 stopped taking: a source without `type`,
    /// credentials beside `git`, and the context inside `git`.
    #[test]
    fn the_check_refuses_a_source_the_builder_does_not_take() {
        let old = json!({"builderRef": "railpack",
            "source": {"git": {"url": "https://github.com/acme/site.git", "contextDir": "web"},
                       "credentialsRef": {"name": "site-git"}}});
        let mut out = Vec::new();
        breaks(&old, &spec_schema(), "spec", &mut out);
        out.sort();
        assert_eq!(
            out,
            [
                "spec.source.credentialsRef: unknown field",
                "spec.source.git.contextDir: unknown field",
                "spec.source.type: Required value",
            ]
        );
    }

    /// Every Build in the fixtures, which stand for what Zeabur Builder serves, fits its CRD.
    #[test]
    fn every_build_in_the_fixtures_fits_the_crd() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/mutation");
        let mut seen = 0;
        for case in std::fs::read_dir(root).unwrap() {
            let input = case.unwrap().path().join("input.yaml");
            let Ok(text) = std::fs::read_to_string(&input) else {
                continue;
            };
            let objects: Vec<Value> = serde_saphyr::from_multiple(&text).unwrap();
            for build in objects.iter().filter(|o| o["kind"] == "Build") {
                fits_the_crd(build);
                seen += 1;
            }
        }
        assert!(seen > 0);
    }

    fn kind(group: &str, kind: &str, plural: &str) -> ServedKind {
        ServedKind {
            group: group.to_owned(),
            kind: kind.to_owned(),
            plural: plural.to_owned(),
            namespaced: true,
        }
    }

    fn upload(request: &str) -> BuildInput {
        BuildInput {
            source: BuildSource::Upload {
                request: request.to_owned(),
            },
            method: BuildMethod::Railpack,
            directory: None,
            dockerfile: None,
            build_variables: Vec::new(),
        }
    }

    fn repository(url: &str, access: GitAccess) -> BuildInput {
        BuildInput {
            source: BuildSource::Git {
                url: url.to_owned(),
                branch: None,
                access,
            },
            ..upload("unused")
        }
    }

    fn token(token: &str) -> GitAccess {
        GitAccess::Token {
            username: "x-access-token".to_owned(),
            token: token.to_owned(),
        }
    }

    /// The fields of a Git source, to change in a test.
    fn git_fields(build: &mut BuildInput) -> (&mut String, &mut Option<String>, &mut GitAccess) {
        let BuildSource::Git {
            url,
            branch,
            access,
        } = &mut build.source
        else {
            panic!("a Git source");
        };
        (url, branch, access)
    }

    fn service() -> BuiltServiceChange {
        BuiltServiceChange {
            name: "site".to_owned(),
            port: None,
            host: None,
            variables: Vec::new(),
            security: None,
            start_command: None,
            build: upload("up-1"),
        }
    }

    fn planned(
        change: BuiltServiceChange,
        registry: Option<&str>,
        issuer: Option<&str>,
    ) -> Result<Plan, PlanError> {
        planned_at(change, registry, issuer, None)
    }

    /// [`planned`] by a Zeabur opened at `public_url`.
    fn planned_at(
        change: BuiltServiceChange,
        registry: Option<&str>,
        issuer: Option<&str>,
        public_url: Option<&str>,
    ) -> Result<Plan, PlanError> {
        let snapshot = Snapshot {
            namespace: "shop".to_owned(),
            ..Snapshot::default()
        };
        let kinds = [
            kind("", "Secret", "secrets"),
            kind("", "Service", "services"),
            kind("apps", "Deployment", "deployments"),
            kind("networking.k8s.io", "Ingress", "ingresses"),
            kind("builder.zeabur.com", "Build", "builds"),
        ];
        let known_hosts = github_host_keys();
        plan(
            Input {
                reads: &Reads {
                    known_hosts: &known_hosts,
                    ..Reads::default()
                },
                cluster: ClusterInputs {
                    kinds: &kinds,
                    ..ClusterInputs::default()
                },
                settings: PlanSettings {
                    build_registry: registry,
                    cluster_issuer: issuer,
                    public_url,
                },
                ..Input::new(&snapshot, "2026-10-23T00:00:00Z")
            },
            &PlanRequest {
                changes: vec![Change::CreateBuiltService(change)],
            },
        )
    }

    /// The host keys the API checked for github.com.
    fn github_host_keys() -> std::collections::BTreeMap<String, String> {
        [(
            "github.com".to_owned(),
            "github.com ssh-ed25519 AAAA\n".to_owned(),
        )]
        .into()
    }

    fn created(plan: &Plan, kind: &str) -> Option<Value> {
        plan.objects
            .iter()
            .find(|o| o.target.kind == kind)
            .map(|o| match &o.write {
                Write::Create { body } => body.clone(),
                Write::Patch { .. }
                | Write::MergePatch { .. }
                | Write::Apply { .. }
                | Write::Delete { .. }
                | Write::EphemeralContainers { .. } => panic!("{kind} is created"),
            })
    }

    fn kinds_of(plan: &Plan) -> Vec<&str> {
        plan.objects
            .iter()
            .map(|o| o.target.kind.as_str())
            .collect()
    }

    /// The Build asks for its token as it is made and builds an uploaded folder into the
    /// registry; the Deployment runs that repository, and the Build comes last.
    #[test]
    fn the_build_asks_for_its_token_and_the_deployment_runs_its_image() {
        let plan = planned(service(), Some("zot.zot.svc:5000/"), None).unwrap();
        let build = created(&plan, "Build").unwrap();
        assert_eq!(
            build["metadata"]["annotations"]["builder.zeabur.com/upload-token-request"],
            "up-1"
        );
        assert_eq!(build["metadata"]["namespace"], "shop");
        assert_eq!(
            build["spec"]["source"],
            json!({"type": "archive", "archive": {}})
        );
        fits_the_crd(&build);
        assert_eq!(
            build["spec"]["output"]["image"],
            "zot.zot.svc:5000/shop/site"
        );
        assert_eq!(build["spec"]["builderRef"], "railpack");
        let deployment = created(&plan, "Deployment").unwrap();
        assert_eq!(
            deployment["spec"]["template"]["spec"]["containers"][0]["image"],
            "zot.zot.svc:5000/shop/site:pending"
        );
        assert_eq!(
            deployment["metadata"]["annotations"]["keel.sh/policy"],
            "force"
        );
        assert_eq!(kinds_of(&plan).last(), Some(&"Build"));
    }

    /// Without a port the service is a worker: no Service, no variables Secret.
    #[test]
    fn a_service_without_a_port_takes_no_connections() {
        let plan = planned(service(), Some("zot:5000"), None).unwrap();
        assert!(created(&plan, "Service").is_none());
        assert!(created(&plan, "Secret").is_none());
        assert!(created(&plan, "Ingress").is_none());
    }

    #[test]
    fn the_runtime_port_matches_the_service() {
        let mut change = service();
        change.variables.push(NameValue {
            name: "PORT".into(),
            value: "3000".into(),
        });
        planned(change.clone(), Some("zot:5000"), None).unwrap();
        change.port = Some(3000);
        planned(change.clone(), Some("zot:5000"), None).unwrap();
        change.port = Some(8080);
        let error = planned(change, Some("zot:5000"), None).unwrap_err();
        assert_eq!(error.code, "port_mismatch");
        assert!(
            error.detail.contains("PORT")
                && error.detail.contains("8080")
                && error.detail.contains("3000")
        );
    }

    /// A port gets a Service and `PORT`; a host gets an Ingress that asks for HTTPS where the
    /// cluster has an issuer.
    #[test]
    fn a_port_and_a_host_open_the_service_to_connections() {
        let mut change = service();
        change.port = Some(8080);
        change.host = Some("site-shop.example.com".to_owned());
        change.variables = vec![NameValue {
            name: "MODE".to_owned(),
            value: "production".to_owned(),
        }];
        let plan = planned(change.clone(), Some("zot:5000"), Some("letsencrypt")).unwrap();
        let service = created(&plan, "Service").unwrap();
        assert_eq!(service["spec"]["ports"][0]["port"], 8080);
        let secret = created(&plan, "Secret").unwrap();
        assert_eq!(secret["metadata"]["name"], "site-env");
        assert_eq!(secret["stringData"]["PORT"], "8080");
        assert_eq!(secret["stringData"]["MODE"], "production");
        let ingress = created(&plan, "Ingress").unwrap();
        assert_eq!(ingress["spec"]["rules"][0]["host"], "site-shop.example.com");
        assert_eq!(ingress["spec"]["tls"][0]["secretName"], "site-tls");
        assert_eq!(
            ingress["metadata"]["annotations"]["cert-manager.io/cluster-issuer"],
            "letsencrypt"
        );
        let no_issuer = planned(change, Some("zot:5000"), None).unwrap();
        assert!(created(&no_issuer, "Ingress").unwrap()["spec"]["tls"].is_null());
    }

    /// Build variables go to the Secret `<name>-build-env`, and the Build reads them from there.
    #[test]
    fn build_variables_are_read_from_a_secret() {
        let mut change = service();
        change.build.build_variables = vec![NameValue {
            name: "NPM_TOKEN".to_owned(),
            value: "s3cret".to_owned(),
        }];
        let plan = planned(change, Some("zot:5000"), None).unwrap();
        let secret = plan
            .objects
            .iter()
            .find(|o| o.target.name == "site-build-env")
            .unwrap();
        assert_eq!(secret.target.kind, "Secret");
        let build = created(&plan, "Build").unwrap();
        assert_eq!(
            build["spec"]["env"][0]["valueFrom"]["secretKeyRef"],
            json!({"name": "site-build-env", "key": "NPM_TOKEN"})
        );
        fits_the_crd(&build);
    }

    /// Railpack images run as a regular user, so the pod is restricted; a Dockerfile's often run
    /// as root, so baseline; a choice wins. The folder and Dockerfile go in the source.
    #[test]
    fn the_security_profile_follows_the_method_unless_chosen() {
        let strict = |change: BuiltServiceChange| {
            let plan = planned(change, Some("zot:5000"), None).unwrap();
            let deployment = created(&plan, "Deployment").unwrap();
            deployment["spec"]["template"]["spec"]["securityContext"]["runAsNonRoot"] == true
        };
        assert!(strict(service()));
        let mut docker = service();
        docker.build.method = BuildMethod::Dockerfile;
        docker.build.directory = Some("./apps/web/".to_owned());
        docker.build.dockerfile = Some("docker/Dockerfile.prod".to_owned());
        assert!(!strict(docker.clone()));
        docker.security = Some(PodSecurityLevel::Restricted);
        assert!(strict(docker.clone()));
        let build = created(&planned(docker, Some("zot:5000"), None).unwrap(), "Build").unwrap();
        assert_eq!(
            build["spec"]["source"],
            json!({"type": "archive", "archive": {},
                   "contextDir": "apps/web", "dockerfile": "docker/Dockerfile.prod"})
        );
        assert_eq!(build["spec"]["builderRef"], "dockerfile");
        fits_the_crd(&build);
    }

    /// Nothing is planned for a cluster without a registry, or for input the Build would refuse.
    #[test]
    fn a_request_the_build_would_refuse_plans_nothing() {
        let code = |change: BuiltServiceChange, registry: Option<&str>| {
            planned(change, registry, None).unwrap_err().code
        };
        assert_eq!(code(service(), None), "no_registry");
        assert_eq!(code(service(), Some("")), "no_registry");
        let with = |edit: &dyn Fn(&mut BuiltServiceChange)| {
            let mut change = service();
            edit(&mut change);
            code(change, Some("zot:5000"))
        };
        assert_eq!(with(&|c| c.name = "Site".to_owned()), "invalid_name");
        assert_eq!(with(&|c| c.build = upload("")), "invalid_request");
        assert_eq!(
            with(&|c| c.build.directory = Some("../x".to_owned())),
            "invalid_path"
        );
        assert_eq!(
            with(&|c| c.host = Some("a.example.com".to_owned())),
            "host_without_port"
        );
        assert_eq!(
            with(&|c| {
                c.port = Some(80);
                c.host = Some("not a host".to_owned());
            }),
            "invalid_host"
        );
    }

    /// `security: privileged` gives no privileged settings: the pod is at least baseline.
    #[test]
    fn a_privileged_choice_plans_no_privileged_pod() {
        let mut change = service();
        change.build.method = BuildMethod::Dockerfile;
        change.security = Some(PodSecurityLevel::Privileged);
        let plan = planned(change, Some("zot:5000"), None).unwrap();
        let deployment = created(&plan, "Deployment").unwrap();
        let pod = &deployment["spec"]["template"]["spec"];
        assert!(
            pod["securityContext"].get("runAsNonRoot").is_none(),
            "{pod}"
        );
        assert_eq!(
            pod["containers"][0]["securityContext"]["allowPrivilegeEscalation"],
            false
        );
        assert!(pod["containers"][0]["securityContext"]["privileged"].is_null());
    }

    /// A host with a wildcard or upper case, a Dockerfile path that leaves the folder and a
    /// build variable name the shell cannot read are refused.
    #[test]
    fn unsafe_hosts_paths_and_build_variables_are_refused() {
        let code = |edit: &dyn Fn(&mut BuiltServiceChange)| {
            let mut change = service();
            change.build.method = BuildMethod::Dockerfile;
            change.port = Some(80);
            edit(&mut change);
            planned(change, Some("zot:5000"), None).unwrap_err().code
        };
        for host in ["*.example.com", "Site.example.com"] {
            assert_eq!(
                code(&|c| c.host = Some(host.to_owned())),
                "invalid_host",
                "{host}"
            );
        }
        for path in ["../Dockerfile", "docker/../../Dockerfile"] {
            assert_eq!(
                code(&|c| c.build.dockerfile = Some(path.to_owned())),
                "invalid_path",
                "{path}"
            );
        }
        assert_eq!(
            code(&|c| c.build.build_variables = vec![NameValue {
                name: "NPM-TOKEN".to_owned(),
                value: String::new()
            }]),
            "invalid_env_name"
        );
    }

    fn git() -> BuiltServiceChange {
        BuiltServiceChange {
            port: Some(8080),
            build: repository("https://github.com/acme/site", GitAccess::Public),
            ..service()
        }
    }

    fn git_plan(change: BuiltServiceChange) -> Result<Plan, PlanError> {
        planned(change, Some("zot:5000"), None)
    }

    /// A public repository is read over HTTPS from its default branch, with no Secret; the
    /// Deployment runs what the `Build` pushes and Keel moves it.
    #[test]
    fn a_public_repository_builds_from_its_default_branch() {
        let plan = git_plan(git()).unwrap();
        let build = created(&plan, "Build").unwrap();
        assert_eq!(
            build["spec"]["source"],
            json!({"type": "git", "git": {"url": "https://github.com/acme/site.git", "ref": "HEAD"}})
        );
        fits_the_crd(&build);
        assert_eq!(build["spec"]["notify"][0]["type"], "keel");
        let deployment = created(&plan, "Deployment").unwrap();
        assert_eq!(
            deployment["spec"]["template"]["spec"]["containers"][0]["image"],
            "zot:5000/shop/site:pending"
        );
        let mut branch = git();
        *git_fields(&mut branch.build).1 = Some(" release/1.4 ".to_owned());
        let build = created(&git_plan(branch).unwrap(), "Build").unwrap();
        assert_eq!(build["spec"]["source"]["git"]["ref"], "release/1.4");
        fits_the_crd(&build);
    }

    /// A token goes in a basic-auth Secret `<name>-git` that Zeabur Builder reads by its label,
    /// and the `Build` names it.
    #[test]
    fn a_token_goes_in_a_secret_the_build_names() {
        let mut change = git();
        *git_fields(&mut change.build).2 = token(" ghp_1 ");
        let plan = git_plan(change).unwrap();
        let secret = plan
            .objects
            .iter()
            .find(|o| o.target.name == "site-git")
            .unwrap();
        let Write::Create { body } = &secret.write else {
            panic!("the Secret is created");
        };
        assert_eq!(body["type"], "kubernetes.io/basic-auth");
        assert_eq!(
            body["metadata"]["labels"]["builder.zeabur.com/git-credentials"],
            "true"
        );
        assert_eq!(body["stringData"]["password"], "ghp_1");
        let build = created(&plan, "Build").unwrap();
        assert_eq!(
            build["spec"]["source"]["git"]["credentialsRef"]["name"],
            "site-git"
        );
        fits_the_crd(&build);
    }

    /// A deploy key reads the repository over SSH. Its Secret trusts the host keys the API
    /// checked and leaves the private key to the apply; a host the API did not check is refused.
    #[test]
    fn a_deploy_key_reads_over_ssh() {
        let mut change = git();
        *git_fields(&mut change.build).2 = GitAccess::DeployKey { known_hosts: None };
        let plan = git_plan(change.clone()).unwrap();
        let build = created(&plan, "Build").unwrap();
        assert_eq!(
            build["spec"]["source"]["git"]["url"],
            "git@github.com:acme/site.git"
        );
        assert_eq!(
            build["spec"]["source"]["git"]["credentialsRef"]["name"],
            "site-git"
        );
        fits_the_crd(&build);
        let secret = created(&plan, "Secret").unwrap();
        assert_eq!(secret["type"], "kubernetes.io/ssh-auth");
        assert_eq!(secret["stringData"]["ssh-privatekey"], FILLED_AT_APPLY);
        assert_eq!(
            secret["stringData"]["known_hosts"],
            "github.com ssh-ed25519 AAAA\n"
        );
        let planned = plan
            .objects
            .iter()
            .find(|o| o.target.kind == "Secret")
            .unwrap();
        assert_eq!(planned.fills, vec![Fill::DeployKey]);

        *git_fields(&mut change.build).0 = "https://gitlab.com/acme/site".to_owned();
        assert_eq!(git_plan(change).unwrap_err().code, "unchecked_host_keys");
    }

    /// A repository the GitHub App reads names its installation and no Secret.
    #[test]
    fn the_github_app_names_its_installation() {
        let mut change = git();
        *git_fields(&mut change.build).2 = GitAccess::GithubApp {
            installation_id: 42,
        };
        let plan = git_plan(change).unwrap();
        let build = created(&plan, "Build").unwrap();
        assert_eq!(
            build["spec"]["source"]["git"]["githubApp"],
            json!({"installationId": 42})
        );
        fits_the_crd(&build);
        assert!(created(&plan, "Secret").is_none_or(|s| s["metadata"]["name"] != "site-git"));
    }

    /// Build options set the directory and Dockerfile on `spec.source` for both sources, and
    /// remove them again, and the Build still fits the CRD.
    #[test]
    fn build_options_keep_the_build_in_the_crd() {
        let mut docker = git();
        docker.build.method = BuildMethod::Dockerfile;
        let mut upload = service();
        upload.build.method = BuildMethod::Dockerfile;
        for build in [
            created(&git_plan(docker).unwrap(), "Build").unwrap(),
            created(&planned(upload, Some("zot:5000"), None).unwrap(), "Build").unwrap(),
        ] {
            let set = with_options(
                &build,
                BuildOptionsChange {
                    build: "site".to_owned(),
                    context_dir: Some("apps/web".to_owned()),
                    dockerfile: Some("Dockerfile.prod".to_owned()),
                    env: Vec::new(),
                    fresh_plan: None,
                    method: None,
                },
            );
            assert_eq!(set["spec"]["source"]["contextDir"], "apps/web");
            assert_eq!(set["spec"]["source"]["dockerfile"], "Dockerfile.prod");
            fits_the_crd(&set);
            let cleared = with_options(
                &set,
                BuildOptionsChange {
                    build: "site".to_owned(),
                    context_dir: Some(String::new()),
                    dockerfile: Some(String::new()),
                    env: Vec::new(),
                    fresh_plan: None,
                    method: None,
                },
            );
            assert_eq!(cleared["spec"]["source"], build["spec"]["source"]);
            fits_the_crd(&cleared);
        }
    }
    /// A service built by the agent names the `agent` `ClusterBuilder`; build options turn a
    /// fresh plan on and off.
    #[test]
    fn the_agent_builder_and_a_fresh_plan() {
        let mut agent = git();
        agent.build.method = BuildMethod::Agent;
        let build = created(&git_plan(agent).unwrap(), "Build").unwrap();
        assert_eq!(build["spec"]["builderRef"], "agent");
        assert_eq!(build["spec"]["source"].get("dockerfile"), None);
        fits_the_crd(&build);
        let options = |fresh_plan| BuildOptionsChange {
            build: "site".to_owned(),
            context_dir: None,
            dockerfile: None,
            env: Vec::new(),
            fresh_plan,
            method: None,
        };
        let fresh = with_options(&build, options(Some(true)));
        assert_eq!(
            fresh["metadata"]["annotations"]["builder.zeabur.com/plan"],
            "fresh"
        );
        let saved = with_options(&fresh, options(Some(false)));
        assert_eq!(
            saved["metadata"]["annotations"].get("builder.zeabur.com/plan"),
            None
        );
        fits_the_crd(&saved);
    }

    /// A private repository keeps its credentials when only the method changes.
    #[test]
    fn another_method_keeps_the_source() {
        let mut private = git();
        *git_fields(&mut private.build).2 = GitAccess::Token {
            username: "acme".to_owned(),
            token: "t".to_owned(),
        };
        let build = created(&git_plan(private).unwrap(), "Build").unwrap();
        let agent = with_options(
            &build,
            BuildOptionsChange {
                build: "site".to_owned(),
                context_dir: None,
                dockerfile: None,
                env: Vec::new(),
                fresh_plan: None,
                method: Some(BuildMethod::Agent),
            },
        );
        assert_eq!(agent["spec"]["builderRef"], "agent");
        assert_eq!(agent["spec"]["source"], build["spec"]["source"]);
        fits_the_crd(&agent);
    }

    /// The form's rules for a repository and a branch are the server's.
    #[test]
    fn a_repository_or_branch_git_would_refuse_plans_nothing() {
        let code = |edit: &dyn Fn(&mut BuildInput)| {
            let mut change = git();
            edit(&mut change.build);
            git_plan(change).unwrap_err().code
        };
        assert_eq!(
            code(&|b| *git_fields(b).0 = "github.com/acme".to_owned()),
            "invalid_repository"
        );
        for branch in ["a..b", "main.lock", "/main"] {
            assert_eq!(
                code(&|b| *git_fields(b).1 = Some(branch.to_owned())),
                "invalid_branch",
                "{branch}"
            );
        }
        assert_eq!(
            code(&|b| *git_fields(b).2 = GitAccess::Token {
                username: String::new(),
                token: "t".to_owned()
            }),
            "invalid_token"
        );
    }

    const LATEST: &str = "zot:5000/shop/site:main-1@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    /// A Deployment `site` with `containers` (name, image) and Keel's policy when `keel` is one.
    fn running_all(
        containers: &[(&str, &str)],
        init: &[(&str, &str)],
        keel: Option<&str>,
    ) -> Value {
        let annotations = keel.map_or_else(|| json!({}), |p| json!({"keel.sh/policy": p}));
        let list = |pairs: &[(&str, &str)]| -> Vec<Value> {
            pairs
                .iter()
                .map(|(name, image)| json!({"name": name, "image": image}))
                .collect()
        };
        json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": "site", "namespace": "shop", "resourceVersion": "3",
                "generation": 1, "annotations": annotations},
            "spec": {"selector": {"matchLabels": {"app": "site"}}, "template": {
                "metadata": {"labels": {"app": "site"}},
                "spec": {"containers": list(containers), "initContainers": list(init)}}}
        })
    }

    fn running(image: &str, keel: bool) -> Value {
        running_all(&[("site", image)], &[], keel.then_some("force"))
    }

    /// A Secret in the namespace, as the snapshot holds it: metadata and type.
    fn secret(name: &str, kind: &str) -> Value {
        json!({"metadata": {"name": name, "namespace": "shop", "resourceVersion": "5"},
               "type": kind})
    }

    /// `build`, made by a create, as Zeabur Builder serves it once it has built `latest`.
    fn served(mut build: Value, name: &str, latest: Option<&str>) -> Value {
        build["metadata"]["name"] = json!(name);
        build["metadata"]["generation"] = json!(1);
        build["metadata"]["resourceVersion"] = json!("7");
        if let Some(latest) = latest {
            build["status"] = json!({"latestImage": latest});
        }
        build
    }

    /// The `Build` a new service with `input` gets.
    fn build_of(input: BuildInput) -> Value {
        let change = BuiltServiceChange {
            build: input,
            ..git()
        };
        created(&git_plan(change).unwrap(), "Build").unwrap()
    }

    /// `change` on a cluster with `workload`, the `Build`s `builds` and the Secrets `secrets`.
    fn on_cluster(
        change: Change,
        workload: Value,
        builds_served: Vec<Value>,
        secrets: &[Value],
    ) -> Result<Plan, PlanError> {
        on_cluster_at(change, workload, builds_served, secrets, None)
    }

    /// [`on_cluster`] by a Zeabur opened at `public_url`.
    fn on_cluster_at(
        change: Change,
        workload: Value,
        builds_served: Vec<Value>,
        secrets: &[Value],
        public_url: Option<&str>,
    ) -> Result<Plan, PlanError> {
        let mut snapshot = Snapshot {
            namespace: "shop".to_owned(),
            secrets: secrets
                .iter()
                .map(|s| serde_json::from_value(s.clone()).unwrap())
                .collect(),
            ..Snapshot::default()
        };
        #[expect(clippy::unwrap_in_result, reason = "a test fixture")]
        match workload["kind"].as_str() {
            Some("CronJob") => snapshot.cron_jobs = vec![serde_json::from_value(workload).unwrap()],
            _ => snapshot.deployments = vec![serde_json::from_value(workload).unwrap()],
        }
        let objects: Vec<Fetched> = builds_served
            .into_iter()
            .map(|object| Fetched {
                resource: builds(),
                name: object["metadata"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                object,
            })
            .collect();
        let kinds = [
            kind("", "Secret", "secrets"),
            kind("apps", "Deployment", "deployments"),
            kind("batch", "CronJob", "cronjobs"),
            kind("builder.zeabur.com", "Build", "builds"),
        ];
        let known_hosts = github_host_keys();
        plan(
            Input {
                reads: &Reads {
                    objects: &objects,
                    known_hosts: &known_hosts,
                    ..Reads::default()
                },
                cluster: ClusterInputs {
                    kinds: &kinds,
                    ..ClusterInputs::default()
                },
                settings: PlanSettings {
                    build_registry: Some("zot:5000"),
                    public_url,
                    ..PlanSettings::default()
                },
                ..Input::new(&snapshot, "2026-11-26T00:00:00Z")
            },
            &PlanRequest {
                changes: vec![change],
            },
        )
    }

    #[test]
    fn only_deleting_with_owned_objects_warns_about_unread_builds() {
        let object = running("example.com/site:v1", false);
        let snapshot = Snapshot {
            namespace: "shop".to_owned(),
            deployments: vec![serde_json::from_value(object.clone()).unwrap()],
            ..Snapshot::default()
        };
        let resource = zeabur_plan::ResourceRef {
            group: "apps".to_owned(),
            version: "v1".to_owned(),
            resource: "deployments".to_owned(),
        };
        let objects = [Fetched {
            resource: resource.clone(),
            name: "site".to_owned(),
            object,
        }];
        for owned in [false, true] {
            let planned = plan(
                Input {
                    reads: &Reads {
                        objects: &objects,
                        builds_refused: true,
                        ..Reads::default()
                    },
                    cluster: ClusterInputs {
                        kinds: &[kind("apps", "Deployment", "deployments")],
                        ..ClusterInputs::default()
                    },
                    ..Input::new(&snapshot, "2026-11-26T00:00:00Z")
                },
                &PlanRequest {
                    changes: vec![Change::Delete {
                        resource: resource.clone(),
                        name: "site".to_owned(),
                        resource_version: None,
                        uid: None,
                        owned,
                        with: None,
                    }],
                },
            )
            .unwrap();
            assert!(matches!(
                write(&planned, "Deployment", "site"),
                Some(Write::Delete { .. })
            ));
            assert_eq!(
                planned
                    .warnings
                    .contains(&zeabur_plan::Warning::BuildsUnknown),
                owned
            );
        }
    }

    fn deployment() -> WorkloadRef {
        WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "site".to_owned(),
        }
    }

    fn set_build(build: BuildInput) -> Change {
        Change::SetBuild(SetBuildChange {
            workload: deployment(),
            container: None,
            build,
        })
    }

    fn after<'a>(plan: &'a Plan, kind: &str, name: &str) -> Option<&'a Value> {
        plan.objects
            .iter()
            .find(|o| o.target.kind == kind && o.target.name == name)
            .and_then(|o| o.after.as_ref())
    }

    fn write<'a>(plan: &'a Plan, kind: &str, name: &str) -> Option<&'a Write> {
        plan.objects
            .iter()
            .find(|o| o.target.kind == kind && o.target.name == name)
            .map(|o| &o.write)
    }

    /// The `stringData` a key edit of the Secret `name` writes.
    fn string_data<'a>(plan: &'a Plan, name: &str) -> &'a Value {
        match write(plan, "Secret", name).expect("the Secret is written") {
            Write::Create { body } | Write::MergePatch { body, .. } | Write::Apply { body, .. } => {
                &body["stringData"]
            }
            Write::Patch { operations, .. } => operations
                .iter()
                .find(|op| op["op"] == "add" && op["path"] == "/stringData")
                .map(|op| &op["value"])
                .expect("the Secret's keys are set"),
            other @ (Write::Delete { .. } | Write::EphemeralContainers { .. }) => {
                panic!("{other:?}")
            }
        }
    }

    /// An image service gets a `Build` of the repository, and its container moves to what the
    /// `Build` pushes, which Keel updates, as for a new Git service.
    #[test]
    fn an_image_service_gets_a_build_and_runs_what_it_pushes() {
        let mut input = repository("https://github.com/acme/site", GitAccess::Public);
        input.directory = Some("web".to_owned());
        let plan = on_cluster(
            set_build(input),
            running("nginx:1.27", false),
            Vec::new(),
            &[],
        )
        .unwrap();
        let build = created(&plan, "Build").unwrap();
        assert_eq!(
            build["spec"]["source"],
            json!({"type": "git", "git": {"url": "https://github.com/acme/site.git", "ref": "HEAD"},
                   "contextDir": "web"})
        );
        assert_eq!(build["spec"]["output"]["image"], "zot:5000/shop/site");
        assert_eq!(build["spec"]["notify"][0]["type"], "keel");
        fits_the_crd(&build);
        let deployment = after(&plan, "Deployment", "site").unwrap();
        assert_eq!(
            deployment["spec"]["template"]["spec"]["containers"][0]["image"],
            "zot:5000/shop/site:pending"
        );
        assert_eq!(
            deployment["metadata"]["annotations"]["keel.sh/policy"],
            "force"
        );
    }

    /// An image service that took new images under the same tag takes new builds once it gets a
    /// `Build`: the builder pushes a new tag for each build, which `keel.sh/match-tag` would skip.
    #[test]
    fn a_same_tag_service_takes_new_builds_once_it_gets_a_build() {
        let mut workload = running("nginx:1.27", true);
        workload["metadata"]["annotations"] = json!({
            "keel.sh/policy": "force", "keel.sh/match-tag": "true",
            "keel.sh/trigger": "poll", "keel.sh/pollSchedule": "@hourly"});
        let plan = on_cluster(set_build(upload("up-1")), workload, Vec::new(), &[]).unwrap();
        let deployment = after(&plan, "Deployment", "site").unwrap();
        assert_eq!(
            deployment["metadata"]["annotations"],
            json!({"keel.sh/policy": "force", "zeabur.com/builds":json!({"site":"site"}).to_string()})
        );
    }

    /// An image service can be given an uploaded folder too: its `Build` asks for an upload token.
    #[test]
    fn an_image_service_gets_a_build_of_an_uploaded_folder() {
        let plan = on_cluster(
            set_build(upload("up-1")),
            running("nginx:1.27", false),
            Vec::new(),
            &[],
        )
        .unwrap();
        let build = created(&plan, "Build").unwrap();
        assert_eq!(
            build["metadata"]["annotations"]["builder.zeabur.com/upload-token-request"],
            "up-1"
        );
        fits_the_crd(&build);
    }

    #[test]
    fn a_rebuild_needs_an_uploaded_folder() {
        let site = served(build_of(upload("up-1")), "site", None);
        let request = Change::Rebuild {
            build: "site".to_owned(),
        };
        let result = on_cluster(request, running(LATEST, true), vec![site], &[]);
        assert_eq!(result.unwrap_err().code, "upload_required");
    }

    #[test]
    fn a_source_edit_keeps_the_existing_keel_webhook() {
        let mut site = served(build_of(upload("up-1")), "site", Some(LATEST));
        let target = json!([{"type":"keel","url":"https://keel.example.org/native"}]);
        site["spec"]["notify"] = target.clone();
        let input = repository("https://github.com/acme/site", GitAccess::Public);
        let plan = on_cluster(set_build(input), running(LATEST, true), vec![site], &[]).unwrap();
        assert_eq!(
            after(&plan, "Build", "site").unwrap()["spec"]["notify"],
            target
        );
    }

    #[test]
    fn changing_source_with_keel_already_on_links_the_build() {
        let mut site = served(build_of(upload("up-1")), "site", Some(LATEST));
        site["spec"]["notify"] = json!([]);
        let input = repository("https://github.com/acme/site", GitAccess::Public);
        let plan = on_cluster(set_build(input), running(LATEST, true), vec![site], &[]).unwrap();
        assert_eq!(
            after(&plan, "Build", "site").unwrap()["spec"]["notify"][0]["type"],
            "keel"
        );
        assert_eq!(
            after(&plan, "Deployment", "site").unwrap()["metadata"]["annotations"]["zeabur.com/builds"],
            json!({"site":"site"}).to_string()
        );
    }

    /// An uploaded folder's `Build` builds the repository instead, with the credentials it is
    /// given; the service already runs what that `Build` pushes, so it is left as it is.
    #[test]
    fn an_upload_service_builds_the_repository_instead() {
        let mut old = upload("up-1");
        old.directory = Some("old".to_owned());
        let build = served(build_of(old), "site", None);
        let mut input = repository("https://github.com/acme/site", token("ghp_1"));
        input.method = BuildMethod::Dockerfile;
        input.directory = Some("web".to_owned());
        input.dockerfile = Some("Dockerfile.prod".to_owned());
        let plan = on_cluster(set_build(input), running(LATEST, true), vec![build], &[]).unwrap();
        assert!(matches!(
            write(&plan, "Build", "site"),
            Some(Write::Patch { .. })
        ));
        let build = after(&plan, "Build", "site").unwrap();
        assert_eq!(
            build["spec"]["source"],
            json!({"type": "git",
                   "git": {"url": "https://github.com/acme/site.git", "ref": "HEAD",
                           "credentialsRef": {"name": "site-git"}},
                   "contextDir": "web", "dockerfile": "Dockerfile.prod"})
        );
        assert_eq!(build["spec"]["builderRef"], "dockerfile");
        fits_the_crd(build);
        assert_eq!(
            created(&plan, "Secret").unwrap()["metadata"]["name"],
            "site-git"
        );
        assert_eq!(
            after(&plan, "Deployment", "site").unwrap()["metadata"]["annotations"]["zeabur.com/builds"],
            json!({"site":"site"}).to_string()
        );
    }

    /// A repository's `Build` builds an uploaded folder instead: it asks for an upload token, and
    /// the credentials Secret goes unless another `Build` reads it.
    #[test]
    fn a_repository_build_builds_an_uploaded_folder_instead() {
        let site = served(
            build_of(repository("https://github.com/acme/site", token("ghp_1"))),
            "site",
            Some(LATEST),
        );
        let credentials = [secret("site-git", "kubernetes.io/basic-auth")];
        let plan = on_cluster(
            set_build(upload("up-2")),
            running(LATEST, true),
            vec![site.clone()],
            &credentials,
        )
        .unwrap();
        let build = after(&plan, "Build", "site").unwrap();
        assert_eq!(
            build["spec"]["source"],
            json!({"type": "archive", "archive": {}})
        );
        assert_eq!(
            build["metadata"]["annotations"]["builder.zeabur.com/upload-token-request"],
            "up-2"
        );
        fits_the_crd(build);
        assert!(matches!(
            write(&plan, "Secret", "site-git"),
            Some(Write::Delete { .. })
        ));

        let api = served(
            build_of(repository("https://github.com/acme/site", token("ghp_1"))),
            "api",
            None,
        );
        let plan = on_cluster(
            set_build(upload("up-2")),
            running(LATEST, true),
            vec![site, api],
            &credentials,
        )
        .unwrap();
        assert!(write(&plan, "Secret", "site-git").is_none());
    }

    #[test]
    fn switching_to_upload_keeps_credentials_used_by_build_variables() {
        for reader in ["site", "worker"] {
            let mut site = served(
                build_of(repository("https://github.com/acme/site", token("ghp_1"))),
                "site",
                Some(LATEST),
            );
            let mut worker = served(build_of(upload("up-1")), "worker", None);
            let build = if reader == "site" {
                &mut site
            } else {
                &mut worker
            };
            build["spec"]["env"] = json!([{
                "name": "TOKEN",
                "valueFrom": {"secretKeyRef": {"name": "site-git", "key": "password"}}
            }]);
            let plan = on_cluster(
                set_build(upload("up-2")),
                running(LATEST, true),
                vec![site, worker],
                &[secret("site-git", "kubernetes.io/basic-auth")],
            )
            .unwrap();
            assert!(matches!(
                write(&plan, "Build", "site"),
                Some(Write::Patch { .. })
            ));
            assert!(write(&plan, "Secret", "site-git").is_none(), "{reader}");
        }
    }

    /// Another repository or branch keeps the kind of credentials the Secret holds and sets the
    /// new ones in it; another kind is refused, since a Secret's type cannot change.
    #[test]
    fn another_repository_sets_its_credentials_in_the_same_secret() {
        let site = served(
            build_of(repository("https://github.com/acme/site", token("ghp_1"))),
            "site",
            Some(LATEST),
        );
        let credentials = [secret("site-git", "kubernetes.io/basic-auth")];
        let mut input = repository("https://gitlab.com/acme/shop", token("glpat_2"));
        *git_fields(&mut input).1 = Some("dev".to_owned());
        let plan = on_cluster(
            set_build(input),
            running(LATEST, true),
            vec![site.clone()],
            &credentials,
        )
        .unwrap();
        let build = after(&plan, "Build", "site").unwrap();
        assert_eq!(
            build["spec"]["source"]["git"],
            json!({"url": "https://gitlab.com/acme/shop.git", "ref": "dev",
                   "credentialsRef": {"name": "site-git"}})
        );
        fits_the_crd(build);
        assert_eq!(string_data(&plan, "site-git")["password"], "glpat_2");

        let key = repository(
            "https://github.com/acme/site",
            GitAccess::DeployKey { known_hosts: None },
        );
        let refused = on_cluster(
            set_build(key),
            running(LATEST, true),
            vec![site],
            &credentials,
        )
        .unwrap_err();
        assert_eq!(refused.code, "credentials_kind_changed");
    }

    /// A folder uploaded again asks for a new token and keeps building the folder it has until
    /// the new one is uploaded; the same request again changes nothing.
    #[test]
    fn a_folder_uploaded_again_keeps_the_last_until_the_new_one() {
        let digest = format!("sha256:{}", "b".repeat(64));
        let mut site = served(build_of(upload("up-1")), "site", Some(LATEST));
        site["spec"]["source"]["archive"]["digest"] = json!(digest);
        let plan = on_cluster(
            set_build(upload("up-2")),
            running(LATEST, true),
            vec![site.clone()],
            &[],
        )
        .unwrap();
        let build = after(&plan, "Build", "site").unwrap();
        assert_eq!(build["spec"]["source"]["archive"]["digest"], json!(digest));
        assert_eq!(
            build["metadata"]["annotations"]["builder.zeabur.com/upload-token-request"],
            "up-2"
        );
        let again = on_cluster(
            set_build(upload("up-1")),
            running(LATEST, true),
            vec![site],
            &[],
        )
        .unwrap_err();
        assert_eq!(again.code, "unchanged");
    }

    /// A `<name>-git` Secret the `Build` does not read is someone else's: connecting a public
    /// repository leaves it alone, and credentials that would go in it are refused.
    #[test]
    fn a_secret_the_build_does_not_read_is_left_alone() {
        let site = served(build_of(upload("up-1")), "site", Some(LATEST));
        let theirs = [secret("site-git", "Opaque")];
        let public = repository("https://github.com/acme/site", GitAccess::Public);
        let plan = on_cluster(
            set_build(public),
            running(LATEST, true),
            vec![site.clone()],
            &theirs,
        )
        .unwrap();
        assert!(write(&plan, "Secret", "site-git").is_none());
        let refused = on_cluster(
            set_build(repository("https://github.com/acme/site", token("ghp_1"))),
            running(LATEST, true),
            vec![site],
            &theirs,
        )
        .unwrap_err();
        assert_eq!(refused.code, "credentials_taken");
    }

    /// New values of build variables the `Build` already reads change only their Secret.
    #[test]
    fn new_values_of_build_variables_are_a_change() {
        let variables = vec![NameValue {
            name: "NPM_TOKEN".to_owned(),
            value: "npm_1".to_owned(),
        }];
        let mut input = repository("https://github.com/acme/site", GitAccess::Public);
        input.build_variables = variables;
        let site = served(build_of(input.clone()), "site", Some(LATEST));
        input.build_variables[0].value = "npm_2".to_owned();
        let plan = on_cluster(
            set_build(input),
            running(LATEST, true),
            vec![site],
            &[secret("site-build-env", "Opaque")],
        )
        .unwrap();
        assert_eq!(string_data(&plan, "site-build-env")["NPM_TOKEN"], "npm_2");
    }

    #[test]
    fn a_build_can_use_its_variables_secret_again_after_removing_the_last_variable() {
        let mut input = repository("https://github.com/acme/site", GitAccess::Public);
        let site = served(build_of(input.clone()), "site", Some(LATEST));
        input.build_variables.push(NameValue {
            name: "NPM_TOKEN".to_owned(),
            value: "new".to_owned(),
        });
        let mut kept = secret("site-build-env", "Opaque");
        kept["metadata"]["labels"] = json!({"zeabur.com/service": "site"});
        let plan =
            on_cluster(set_build(input), running(LATEST, true), vec![site], &[kept]).unwrap();
        assert!(!matches!(
            write(&plan, "Secret", "site-build-env"),
            Some(Write::Create { .. })
        ));
        assert_eq!(string_data(&plan, "site-build-env")["NPM_TOKEN"], "new");
    }

    /// The same settings change nothing for the container that runs the `Build`'s image, but move
    /// another container to the image it made last and leave the `Build` as it is.
    #[test]
    fn the_same_build_moves_another_container() {
        let input = repository("https://github.com/acme/site", GitAccess::Public);
        let site = served(build_of(input.clone()), "site", Some(LATEST));
        let workload = running_all(
            &[("site", LATEST), ("worker", "nginx:1.27")],
            &[],
            Some("force"),
        );
        let on = |container: &str| {
            Change::SetBuild(SetBuildChange {
                workload: deployment(),
                container: Some(container.to_owned()),
                build: input.clone(),
            })
        };
        let unchanged =
            on_cluster(on("site"), workload.clone(), vec![site.clone()], &[]).unwrap_err();
        assert_eq!(unchanged.code, "unchanged");
        let site_spec = site["spec"].clone();
        let plan = on_cluster(on("worker"), workload, vec![site], &[]).unwrap();
        let deployment = after(&plan, "Deployment", "site").unwrap();
        assert_eq!(
            deployment["spec"]["template"]["spec"]["containers"][1]["image"],
            LATEST
        );
        assert_eq!(after(&plan, "Build", "site").unwrap()["spec"], site_spec);
    }

    /// A `<name>-build-env` Secret no `Build` reads is someone else's: a new `Build` creates its
    /// own, which the cluster refuses, rather than change it.
    #[test]
    fn a_variables_secret_the_build_does_not_read_is_not_changed() {
        let mut input = repository("https://github.com/acme/site", GitAccess::Public);
        input.build_variables = vec![NameValue {
            name: "NPM_TOKEN".to_owned(),
            value: "npm_1".to_owned(),
        }];
        let plan = on_cluster(
            set_build(input),
            running("nginx:1.27", false),
            Vec::new(),
            &[secret("site-build-env", "Opaque")],
        )
        .unwrap();
        assert!(matches!(
            write(&plan, "Secret", "site-build-env"),
            Some(Write::Create { .. })
        ));
    }

    fn cron_job() -> Value {
        json!({
            "apiVersion": "batch/v1", "kind": "CronJob",
            "metadata": {"name": "site", "namespace": "shop", "resourceVersion": "3"},
            "spec": {"schedule": "0 * * * *", "jobTemplate": {"spec": {"template": {
                "spec": {"containers": [{"name": "site", "image": "nginx:1.27"}],
                         "restartPolicy": "OnFailure"}}}}}
        })
    }

    fn cron_ref() -> WorkloadRef {
        WorkloadRef {
            kind: WorkloadKind::CronJob,
            name: "site".to_owned(),
        }
    }

    /// A Job or CronJob runs to completion, so it is not given a `Build`.
    #[test]
    fn a_cron_job_is_not_given_a_build() {
        let change = Change::SetBuild(SetBuildChange {
            workload: cron_ref(),
            container: None,
            build: upload("up-1"),
        });
        let refused = on_cluster(change, cron_job(), Vec::new(), &[]).unwrap_err();
        assert_eq!(refused.code, "not_updatable");
    }

    /// A CronJob has no `Build` to stop, even when one shares its name.
    #[test]
    fn a_cron_job_has_no_build_to_stop() {
        let build = served(
            build_of(repository("https://github.com/acme/site", token("ghp_1"))),
            "site",
            Some(LATEST),
        );
        let change = Change::RemoveBuild {
            workload: cron_ref(),
        };
        let refused = on_cluster(change, cron_job(), vec![build], &[]).unwrap_err();
        assert_eq!(refused.code, "not_updatable");
    }

    fn remove_build() -> Change {
        Change::RemoveBuild {
            workload: deployment(),
        }
    }

    /// Stopping a build deletes the `Build` and the credentials only it reads, pins each
    /// container that runs its newest tag to that image's digest, leaves init containers and
    /// other images alone, and turns Keel off.
    #[test]
    fn stopping_a_build_pins_what_runs_and_turns_keel_off() {
        let site = served(
            build_of(repository("https://github.com/acme/site", token("ghp_1"))),
            "site",
            Some(LATEST),
        );
        let workload = running_all(
            &[
                ("site", "zot:5000/shop/site:main-1"),
                ("proxy", "nginx:1.27"),
            ],
            &[("migrate", "zot:5000/shop/site:main-1")],
            Some("force"),
        );
        let credentials = [secret("site-git", "kubernetes.io/basic-auth")];
        let plan = on_cluster(remove_build(), workload, vec![site], &credentials).unwrap();
        assert!(matches!(
            write(&plan, "Build", "site"),
            Some(Write::Delete { .. })
        ));
        assert!(matches!(
            write(&plan, "Secret", "site-git"),
            Some(Write::Delete { .. })
        ));
        let deployment = after(&plan, "Deployment", "site").unwrap();
        let pod = &deployment["spec"]["template"]["spec"];
        assert_eq!(pod["containers"][0]["image"], LATEST);
        assert_eq!(pod["containers"][1]["image"], "nginx:1.27");
        assert_eq!(
            pod["initContainers"][0]["image"],
            "zot:5000/shop/site:main-1"
        );
        assert!(deployment["metadata"]["annotations"]["keel.sh/policy"].is_null());
    }

    /// Given a `Build` with variables, when it stops, then their Secret goes too, so the service
    /// can be built with variables again.
    #[test]
    fn stopping_a_build_deletes_the_variables_only_it_reads() {
        let mut input = repository("https://github.com/acme/site", GitAccess::Public);
        input.build_variables = vec![NameValue {
            name: "NPM_TOKEN".to_owned(),
            value: "npm_1".to_owned(),
        }];
        let site = served(build_of(input), "site", Some(LATEST));
        let mut worker = served(site.clone(), "worker", None);
        worker["spec"]["output"]["image"] = json!("zot:5000/shop/worker");
        let variables = [secret("site-build-env", "Opaque")];
        let stop =
            |builds| on_cluster(remove_build(), running(LATEST, true), builds, &variables).unwrap();
        assert!(matches!(
            write(&stop(vec![site.clone()]), "Secret", "site-build-env"),
            Some(Write::Delete { .. })
        ));
        assert!(write(&stop(vec![site, worker]), "Secret", "site-build-env").is_none());
    }

    /// A container on a digest keeps it, and Keel and the credentials stay while another
    /// `Build` makes an image of the service or reads the Secret.
    #[test]
    fn stopping_a_build_keeps_what_another_build_uses() {
        let site = served(
            build_of(repository("https://github.com/acme/site", token("ghp_1"))),
            "site",
            Some(LATEST),
        );
        let mut worker = served(
            build_of(repository("https://github.com/acme/site", token("ghp_1"))),
            "worker",
            None,
        );
        worker["spec"]["output"]["image"] = json!("zot:5000/shop/worker");
        let workload = running_all(
            &[("site", LATEST), ("worker", "zot:5000/shop/worker:pending")],
            &[],
            Some("force"),
        );
        let credentials = [secret("site-git", "kubernetes.io/basic-auth")];
        let plan = on_cluster(remove_build(), workload, vec![site, worker], &credentials).unwrap();
        assert!(matches!(
            write(&plan, "Build", "site"),
            Some(Write::Delete { .. })
        ));
        assert!(write(&plan, "Secret", "site-git").is_none());
        assert!(write(&plan, "Deployment", "site").is_none());
    }

    /// A service without a `Build` of its name has nothing to stop.
    #[test]
    fn stopping_a_service_without_a_build_plans_nothing() {
        let refused =
            on_cluster(remove_build(), running("nginx:1.27", true), Vec::new(), &[]).unwrap_err();
        assert_eq!(refused.code, "unknown_build");
    }

    const PUBLIC_URL: &str = "https://zeabur.example.com";
    const DEPLOYMENTS_TAB: &str =
        "https://zeabur.example.com/projects/shop/services/Deployment/site?tab=deployments";

    /// With a public URL, a new service's `Build` links its commit statuses to the service's
    /// Deployments tab, beside the annotation that asks for an upload token.
    #[test]
    fn a_new_build_links_to_the_deployments_tab() {
        let plan = planned_at(git(), Some("zot:5000"), None, Some(PUBLIC_URL)).unwrap();
        let build = created(&plan, "Build").unwrap();
        assert_eq!(
            build["metadata"]["annotations"],
            json!({"builder.zeabur.com/details-url": DEPLOYMENTS_TAB})
        );
        let plan = planned_at(service(), Some("zot:5000"), None, Some(PUBLIC_URL)).unwrap();
        let build = created(&plan, "Build").unwrap();
        assert_eq!(
            build["metadata"]["annotations"],
            json!({"builder.zeabur.com/details-url": DEPLOYMENTS_TAB,
                   "builder.zeabur.com/upload-token-request": "up-1"})
        );
    }

    /// Without a public URL, a new service's `Build` has no link: a Git `Build` has no
    /// annotations at all.
    #[test]
    fn without_a_public_url_a_new_build_has_no_link() {
        let build = created(&git_plan(git()).unwrap(), "Build").unwrap();
        assert!(build["metadata"].get("annotations").is_none());
        let build = created(
            &planned(service(), Some("zot:5000"), None).unwrap(),
            "Build",
        )
        .unwrap();
        assert_eq!(
            build["metadata"]["annotations"],
            json!({"builder.zeabur.com/upload-token-request": "up-1"})
        );
    }

    /// A running service given a `Build` gets the link, and so does a `Build` made before
    /// Zeabur set it, the next time its source is set; once linked, setting the same source
    /// again changes nothing.
    #[test]
    fn setting_a_build_links_it_to_the_deployments_tab() {
        let input = repository("https://github.com/acme/site", GitAccess::Public);
        let plan = on_cluster_at(
            set_build(input.clone()),
            running("nginx:1.27", false),
            Vec::new(),
            &[],
            Some(PUBLIC_URL),
        )
        .unwrap();
        assert_eq!(
            created(&plan, "Build").unwrap()["metadata"]["annotations"],
            json!({"builder.zeabur.com/details-url": DEPLOYMENTS_TAB})
        );
        let unlinked = served(build_of(input.clone()), "site", None);
        let plan = on_cluster_at(
            set_build(input.clone()),
            running(LATEST, true),
            vec![unlinked.clone()],
            &[],
            Some(PUBLIC_URL),
        )
        .unwrap();
        let build = after(&plan, "Build", "site").unwrap();
        assert_eq!(
            build["metadata"]["annotations"],
            json!({"builder.zeabur.com/details-url": DEPLOYMENTS_TAB})
        );
        let mut linked = unlinked;
        linked["metadata"]["annotations"] =
            json!({"builder.zeabur.com/details-url": DEPLOYMENTS_TAB});
        let again = on_cluster_at(
            set_build(input),
            running(LATEST, true),
            vec![linked],
            &[],
            Some(PUBLIC_URL),
        )
        .unwrap_err();
        assert_eq!(again.code, "unchanged");
    }

    /// Without a public URL, setting the source of a `Build` that exists writes no link.
    #[test]
    fn without_a_public_url_setting_a_build_writes_no_link() {
        let input = repository("https://github.com/acme/site", GitAccess::Public);
        let build = served(build_of(input.clone()), "site", None);
        let refused =
            on_cluster(set_build(input), running(LATEST, true), vec![build], &[]).unwrap_err();
        assert_eq!(refused.code, "unchanged");
    }

    /// The whole `Build` a service from an uploaded folder makes.
    #[test]
    fn an_uploaded_folder_makes_this_build() {
        let mut change = service();
        change.build.method = BuildMethod::Dockerfile;
        change.build.directory = Some("apps/web".to_owned());
        change.build.dockerfile = Some("Dockerfile.prod".to_owned());
        change.build.build_variables = vec![NameValue {
            name: "NPM_TOKEN".to_owned(),
            value: "s3cret".to_owned(),
        }];
        let build = created(&planned(change, Some("zot:5000"), None).unwrap(), "Build").unwrap();
        assert_eq!(
            build,
            json!({
                "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
                "metadata": {"name": "site", "namespace": "shop",
                    "labels": {"app.kubernetes.io/name": "site", "zeabur.com/service": "site"},
                    "annotations": {"builder.zeabur.com/upload-token-request": "up-1"}},
                "spec": {"builderRef": "dockerfile",
                    "source": {"type": "archive", "archive": {}, "contextDir": "apps/web",
                        "dockerfile": "Dockerfile.prod"},
                    "output": {"image": "zot:5000/shop/site"},
                    "env": [{"name": "NPM_TOKEN", "valueFrom": {"secretKeyRef":
                        {"name": "site-build-env", "key": "NPM_TOKEN"}}}],
                    "notify": [{"type": "keel",
                        "url": "http://keel.keel.svc.cluster.local:9300/v1/webhooks/native"}]}
            })
        );
    }

    /// The whole `Build` a service from a Git repository makes, with a token and with the GitHub
    /// App.
    #[test]
    fn a_git_repository_makes_this_build() {
        let build = |access: GitAccess, branch: Option<&str>| {
            let mut change = git();
            let (_, b, a) = git_fields(&mut change.build);
            *a = access;
            *b = branch.map(str::to_owned);
            created(&git_plan(change).unwrap(), "Build").unwrap()
        };
        let expected = |source: Value| {
            json!({
                "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
                "metadata": {"name": "site", "namespace": "shop",
                    "labels": {"app.kubernetes.io/name": "site", "zeabur.com/service": "site"}},
                "spec": {"builderRef": "railpack", "source": source,
                    "output": {"image": "zot:5000/shop/site"},
                    "notify": [{"type": "keel",
                        "url": "http://keel.keel.svc.cluster.local:9300/v1/webhooks/native"}]}
            })
        };
        let token = GitAccess::Token {
            username: "x-access-token".to_owned(),
            token: "ghp_1".to_owned(),
        };
        assert_eq!(
            build(token, Some("main")),
            expected(json!({"type": "git",
                "git": {"url": "https://github.com/acme/site.git", "ref": "main",
                    "credentialsRef": {"name": "site-git"}}}))
        );
        let app = GitAccess::GithubApp {
            installation_id: 42,
        };
        assert_eq!(
            build(app, None),
            expected(json!({"type": "git",
                "git": {"url": "https://github.com/acme/site.git", "ref": "HEAD",
                    "githubApp": {"installationId": 42}}}))
        );
    }
}
