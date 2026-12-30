//! Adopting a namespace, letting it go and a project's details: each is one patch of the
//! Namespace that changes the one label or the annotations asked for and nothing else, applies
//! to the Namespace as stored, and is refused for the namespaces Kubernetes keeps for itself.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod tests {
    use json_patch::PatchOperation;
    use serde_json::{Value, json};
    use zeabur_graph::Snapshot;
    use zeabur_model::{GapRule, ProjectIcon, WorkloadKind, WorkloadRef};
    use zeabur_plan::checks::ResourceRef;
    use zeabur_plan::json::apply_patch;
    use zeabur_plan::{
        Change, ClusterInputs, Conventions, ErrorKind, Fetched, Input, NodeCapacity, Plan,
        PlanError, PlanRequest, Reads, Warning, Write, plan, plan_with,
    };

    const LABEL: &str = "zeabur.com/project";

    fn namespace(name: &str, labels: &Value, annotations: Option<Value>) -> Value {
        let mut object = json!({
            "apiVersion": "v1", "kind": "Namespace",
            "metadata": {"name": name, "resourceVersion": "7", "uid": "u-1", "labels": labels},
            "spec": {"finalizers": ["kubernetes"]},
            "status": {"phase": "Active"}
        });
        if let Some(annotations) = annotations {
            object["metadata"]["annotations"] = annotations;
        }
        object
    }

    fn shop(adopted: bool) -> Value {
        let mut labels = json!({"kubernetes.io/metadata.name": "shop", "team": "web"});
        if adopted {
            labels[LABEL] = json!("true");
        }
        namespace("shop", &labels, None)
    }

    fn planned(namespace: Option<&Value>, changes: Vec<Change>) -> Result<Plan, PlanError> {
        let snapshot = Snapshot::default();
        plan(
            Input {
                reads: &Reads {
                    namespace,
                    ..Reads::default()
                },
                cluster: ClusterInputs {
                    storage_classes: None,
                    ..ClusterInputs::default()
                },
                ..Input::new(&snapshot, "2026-10-15T00:00:00Z")
            },
            &PlanRequest { changes },
        )
    }

    /// The one patch of the plan, applied to `stored`, and its operations.
    fn applied(plan: &Plan, stored: &Value) -> (Value, Vec<PatchOperation>) {
        assert_eq!(plan.objects.len(), 1);
        let object = &plan.objects[0];
        assert_eq!(
            (
                object.target.api_version.as_str(),
                object.target.plural.as_str()
            ),
            ("v1", "namespaces")
        );
        assert!(!object.target.namespaced());
        let Write::Patch { operations, .. } = &object.write else {
            panic!("a Namespace is patched");
        };
        assert_eq!(
            operations[0],
            zeabur_plan::json::test("/metadata/resourceVersion", json!("7"))
        );
        (apply_patch(stored, operations).unwrap(), operations.clone())
    }

    /// `after` is `before` with only the label or annotation `key` of `map` changed to `value`.
    fn only(before: &Value, after: &Value, map: &str, key: &str, value: Option<&str>) {
        let mut expected = before.clone();
        let entries = expected["metadata"]
            .as_object_mut()
            .unwrap()
            .entry(map)
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .unwrap();
        match value {
            Some(value) => {
                entries.insert(key.to_owned(), json!(value));
            }
            None => {
                entries.remove(key);
            }
        }
        assert_eq!(after, &expected);
    }

    #[test]
    fn adopting_adds_the_project_label_and_nothing_else() {
        let stored = shop(false);
        let plan = planned(Some(&stored), vec![Change::Adopt]).unwrap();
        let (after, operations) = applied(&plan, &stored);
        only(&stored, &after, "labels", LABEL, Some("true"));
        assert_eq!(
            operations[1..],
            [
                zeabur_plan::json::test(
                    "/metadata/labels",
                    json!(stored.pointer("/metadata/labels"))
                ),
                zeabur_plan::json::add("/metadata/labels/zeabur.com~1project", json!("true"))
            ]
        );
        assert_eq!(plan.impact, []);
        assert_eq!(
            plan.objects[0]
                .changes
                .iter()
                .map(|c| c.path.as_str())
                .collect::<Vec<_>>(),
            ["metadata.labels.zeabur.com/project"]
        );
    }

    #[test]
    fn a_namespace_without_labels_gets_the_one_label() {
        let mut stored = shop(false);
        stored["metadata"].as_object_mut().unwrap().remove("labels");
        let plan = planned(Some(&stored), vec![Change::Adopt]).unwrap();
        let (after, _) = applied(&plan, &stored);
        only(&stored, &after, "labels", LABEL, Some("true"));
    }

    #[test]
    fn adopting_a_namespace_with_empty_labels_only_adds_the_label() {
        let stored = namespace("shop", &json!({}), None);
        let plan = planned(Some(&stored), vec![Change::Adopt]).unwrap();
        let (after, _) = applied(&plan, &stored);
        only(&stored, &after, "labels", LABEL, Some("true"));
        let changes = &plan.objects[0].changes;
        assert_eq!(changes.len(), 1, "{changes:?}");
        assert_eq!(changes[0].path, "metadata.labels.zeabur.com/project");
        assert_eq!(
            (changes[0].before.as_deref(), changes[0].after.as_deref()),
            (None, Some("true"))
        );
    }

    #[test]
    fn letting_go_removes_the_project_label_and_nothing_else() {
        let stored = shop(true);
        let plan = planned(Some(&stored), vec![Change::Unadopt]).unwrap();
        let (after, operations) = applied(&plan, &stored);
        only(&stored, &after, "labels", LABEL, None);
        // The value removed is tested first.
        assert!(matches!(&operations[1], PatchOperation::Test(op) if op.value == "true"));
        // A patch planned against an older Namespace does not apply to a newer one.
        let mut newer = stored;
        newer["metadata"]["resourceVersion"] = json!("8");
        assert!(apply_patch(&newer, &operations).is_err());
    }

    #[test]
    fn the_namespaces_kubernetes_and_zeabur_keep_are_never_adopted() {
        for name in [
            "kube-system",
            "kube-public",
            "kube-node-lease",
            "zeabur-api-tokens",
            "zeabur-s3-destinations",
        ] {
            let stored = namespace(name, &json!({}), None);
            let error = planned(Some(&stored), vec![Change::Adopt]).unwrap_err();
            assert_eq!(error.kind, ErrorKind::SystemNamespace, "{name}");
            assert_eq!(error.code, "system_namespace");
        }
    }

    #[test]
    fn adopting_twice_or_letting_go_of_a_namespace_that_is_not_a_project_is_refused() {
        let error = planned(Some(&shop(true)), vec![Change::Adopt]).unwrap_err();
        assert_eq!(
            (error.kind, error.code.as_str()),
            (ErrorKind::Conflict, "already_adopted")
        );
        let error = planned(Some(&shop(false)), vec![Change::Unadopt]).unwrap_err();
        assert_eq!(
            (error.kind, error.code.as_str()),
            (ErrorKind::Conflict, "not_adopted")
        );
        let error = planned(None, vec![Change::Adopt]).unwrap_err();
        assert_eq!(error.kind, ErrorKind::NotFound);
    }

    const WARN: &str = "pod-security.kubernetes.io/warn";

    #[test]
    fn warning_at_restricted_adds_the_warn_label_and_nothing_else() {
        let stored = shop(true);
        let change: Change = serde_json::from_value(json!({"op": "warnRestricted"})).unwrap();
        let plan = planned(Some(&stored), vec![change]).unwrap();
        let (after, _) = applied(&plan, &stored);
        only(&stored, &after, "labels", WARN, Some("restricted"));
    }

    #[test]
    fn warning_at_restricted_is_refused_with_a_warn_label_or_outside_a_project() {
        let mut stored = shop(true);
        stored["metadata"]["labels"][WARN] = json!("baseline");
        let error = planned(Some(&stored), vec![Change::WarnRestricted]).unwrap_err();
        assert_eq!(
            (error.kind, error.code.as_str()),
            (ErrorKind::Conflict, "already_warns")
        );
        let error = planned(Some(&shop(false)), vec![Change::WarnRestricted]).unwrap_err();
        assert_eq!(
            (error.kind, error.code.as_str()),
            (ErrorKind::Conflict, "not_adopted")
        );
    }

    const SKIPPED: &str = "zeabur.com/skipped-suggestions";

    fn skip(rule: GapRule, about: &[&str], skipped: bool) -> Change {
        Change::SkipSuggestion {
            rule,
            about: about.iter().map(|&object| object.to_owned()).collect(),
            skipped,
        }
    }

    #[test]
    fn a_skipped_suggestion_is_kept_on_the_namespace_until_it_is_restored() {
        let stored = shop(true);
        let both = ["Deployment/api", "Deployment/worker"];
        let plan = planned(
            Some(&stored),
            vec![skip(GapRule::EphemeralData, &both, true)],
        )
        .unwrap();
        let (after, _) = applied(&plan, &stored);
        only(
            &stored,
            &after,
            "annotations",
            SKIPPED,
            Some("ephemeral-data/Deployment/api,ephemeral-data/Deployment/worker"),
        );

        let one = planned(
            Some(&after),
            vec![skip(GapRule::EphemeralData, &both[..1], false)],
        )
        .unwrap();
        let (left, _) = applied(&one, &after);
        only(
            &after,
            &left,
            "annotations",
            SKIPPED,
            Some("ephemeral-data/Deployment/worker"),
        );
    }

    #[test]
    fn only_a_suggestion_of_a_project_can_be_skipped() {
        let refused = |adopted: bool, change: Change| {
            let error = planned(Some(&shop(adopted)), vec![change]).unwrap_err();
            (error.kind, error.code)
        };
        let api = ["Deployment/api"];
        assert_eq!(
            refused(false, skip(GapRule::EphemeralData, &api, true)),
            (ErrorKind::Conflict, "not_adopted".into())
        );
        assert_eq!(
            refused(true, skip(GapRule::DanglingRoute, &["HTTPRoute/web"], true)),
            (ErrorKind::BadRequest, "suggestion_broken".into())
        );
        // A comma would end the entry in the annotation.
        assert_eq!(
            refused(
                true,
                skip(GapRule::EphemeralData, &["Deployment/a,b"], true)
            ),
            (ErrorKind::BadRequest, "suggestion_object".into())
        );
    }

    fn details(name: Option<&str>, description: Option<&str>, icon: Option<ProjectIcon>) -> Change {
        Change::Details {
            display_name: name.map(str::to_owned),
            description: description.map(str::to_owned),
            icon,
        }
    }

    #[test]
    fn details_are_the_three_annotations_and_nothing_else() {
        let stored = shop(true);
        let plan = planned(
            Some(&stored),
            vec![details(
                Some(" Shop "),
                Some("The web shop.\nAnd its jobs."),
                Some(ProjectIcon::Storefront),
            )],
        )
        .unwrap();
        let (after, _) = applied(&plan, &stored);
        let mut expected = stored;
        expected["metadata"]["annotations"] = json!({
            "zeabur.com/display-name": "Shop",
            "zeabur.com/description": "The web shop.\nAnd its jobs.",
            "zeabur.com/icon": "storefront",
        });
        assert_eq!(after, expected);

        // Changing one replaces it (testing the old value); leaving one out removes it; other
        // annotations stay.
        let stored = namespace(
            "shop",
            &json!({LABEL: "true"}),
            Some(json!({
                "zeabur.com/display-name": "Shop",
                "zeabur.com/icon": "storefront",
                "owner": "web-team",
            })),
        );
        let plan = planned(
            Some(&stored),
            vec![details(Some("Store"), None, Some(ProjectIcon::Storefront))],
        )
        .unwrap();
        let (after, operations) = applied(&plan, &stored);
        only(
            &stored,
            &after,
            "annotations",
            "zeabur.com/display-name",
            Some("Store"),
        );
        assert!(operations.contains(&zeabur_plan::json::test(
            "/metadata/annotations/zeabur.com~1display-name",
            json!("Shop")
        )));
        let plan = planned(Some(&stored), vec![details(Some("Shop"), None, None)]).unwrap();
        let (after, _) = applied(&plan, &stored);
        only(&stored, &after, "annotations", "zeabur.com/icon", None);
    }

    #[test]
    fn details_that_are_already_so_too_long_or_of_a_namespace_that_is_not_a_project_are_refused() {
        let error = planned(Some(&shop(true)), vec![details(None, Some("  "), None)]).unwrap_err();
        assert_eq!(error.code, "unchanged");
        let long = "x".repeat(zeabur_model::DISPLAY_NAME_MAX + 1);
        let error = planned(Some(&shop(true)), vec![details(Some(&long), None, None)]).unwrap_err();
        assert_eq!(error.code, "display_name_too_long");
        let error =
            planned(Some(&shop(true)), vec![details(Some("a\nb"), None, None)]).unwrap_err();
        assert_eq!(error.code, "display_name_not_text");
        let error =
            planned(Some(&shop(false)), vec![details(Some("Shop"), None, None)]).unwrap_err();
        assert_eq!(error.code, "not_adopted");
        // Adopting with details in one plan: one patch, the label and the annotation.
        let stored = shop(false);
        let plan = planned(
            Some(&stored),
            vec![Change::Adopt, details(Some("Shop"), None, None)],
        )
        .unwrap();
        let (after, _) = applied(&plan, &stored);
        assert_eq!(after["metadata"]["labels"][LABEL], "true");
        assert_eq!(
            after["metadata"]["annotations"]["zeabur.com/display-name"],
            "Shop"
        );
    }

    fn limits(memory: Option<&str>, cpu: Option<&str>) -> Change {
        Change::BuildLimits {
            build_memory: memory.map(str::to_owned),
            build_cpu: cpu.map(str::to_owned),
        }
    }

    #[test]
    fn build_limits_are_the_two_builder_annotations_and_nothing_else() {
        let stored = namespace(
            "shop",
            &json!({LABEL: "true"}),
            Some(json!({"zeabur.com/display-name": "Shop", "owner": "web-team"})),
        );
        let plan = planned(Some(&stored), vec![limits(Some(" 2Gi "), Some("500m"))]).unwrap();
        let (after, _) = applied(&plan, &stored);
        let mut expected = stored.clone();
        expected["metadata"]["annotations"]["builder.zeabur.com/build-memory"] = json!("2Gi");
        expected["metadata"]["annotations"]["builder.zeabur.com/build-cpu"] = json!("500m");
        assert_eq!(after, expected);

        let with_limits = after;
        let plan = planned(Some(&with_limits), vec![limits(Some("4Gi"), None)]).unwrap();
        let (changed, operations) = applied(&plan, &with_limits);
        assert_eq!(
            changed["metadata"]["annotations"]["builder.zeabur.com/build-memory"],
            "4Gi"
        );
        assert_eq!(changed["metadata"]["annotations"]["owner"], "web-team");
        assert!(changed["metadata"]["annotations"]["builder.zeabur.com/build-cpu"].is_null());
        assert!(operations.contains(&zeabur_plan::json::test(
            "/metadata/annotations/builder.zeabur.com~1build-memory",
            json!("2Gi")
        )));

        let plan = planned(Some(&with_limits), vec![limits(None, None)]).unwrap();
        let (cleared, _) = applied(&plan, &with_limits);
        assert_eq!(
            cleared["metadata"]["annotations"],
            stored["metadata"]["annotations"]
        );
    }

    #[test]
    fn build_limits_that_are_not_quantities_unchanged_or_of_no_project_are_refused() {
        for bad in ["lots", "2GB", "0", "-1Gi", "1 Gi"] {
            let error = planned(Some(&shop(true)), vec![limits(Some(bad), None)]).unwrap_err();
            assert_eq!(error.code, "build_memory_invalid", "{bad}");
            let error = planned(Some(&shop(true)), vec![limits(None, Some(bad))]).unwrap_err();
            assert_eq!(error.code, "build_cpu_invalid", "{bad}");
        }
        let error = planned(Some(&shop(true)), vec![limits(Some("  "), None)]).unwrap_err();
        assert_eq!(error.code, "unchanged");
        let error = planned(Some(&shop(false)), vec![limits(Some("2Gi"), None)]).unwrap_err();
        assert_eq!(error.code, "not_adopted");
    }

    fn planned_on(
        capacity: Option<NodeCapacity>,
        namespace: &Value,
        changes: Vec<Change>,
    ) -> Result<Plan, PlanError> {
        let snapshot = Snapshot::default();
        plan(
            Input {
                reads: &Reads {
                    namespace: Some(namespace),
                    ..Reads::default()
                },
                cluster: ClusterInputs {
                    node_capacity: capacity.as_ref(),
                    ..ClusterInputs::default()
                },
                ..Input::new(&snapshot, "2026-10-15T00:00:00Z")
            },
            &PlanRequest { changes },
        )
    }

    #[test]
    fn build_limits_above_the_largest_node_are_refused_and_unread_nodes_warn() {
        let capacity = Some(NodeCapacity {
            memory_bytes: 4 << 30,
            cpu_millicores: 2000,
        });
        let stored = shop(true);
        let error = planned_on(capacity, &stored, vec![limits(Some("8Gi"), None)]).unwrap_err();
        assert_eq!(error.code, "build_memory_too_large");
        let error = planned_on(capacity, &stored, vec![limits(None, Some("2500m"))]).unwrap_err();
        assert_eq!(error.code, "build_cpu_too_large");
        let plan = planned_on(capacity, &stored, vec![limits(Some("4Gi"), Some("2"))]).unwrap();
        assert_eq!(plan.warnings, Vec::<Warning>::new());

        let plan = planned_on(None, &stored, vec![limits(Some("8Gi"), None)]).unwrap();
        assert_eq!(plan.warnings, vec![Warning::NodeCapacityUnknown]);
        let plan = planned_on(None, &stored, vec![limits(None, None)]);
        assert_eq!(plan.unwrap_err().code, "unchanged");
    }

    #[test]
    fn a_namespace_change_is_not_planned_with_changes_to_objects() {
        let error = planned(
            Some(&shop(false)),
            vec![
                Change::Adopt,
                Change::Restart {
                    workload: WorkloadRef {
                        kind: WorkloadKind::Deployment,
                        name: "web".to_owned(),
                    },
                },
            ],
        )
        .unwrap_err();
        assert_eq!(error.code, "namespace_change_alone");
    }

    #[test]
    fn the_changes_read_back_as_the_api_sends_them() {
        let adopt: Change = serde_json::from_value(json!({"op": "adopt"})).unwrap();
        assert_eq!(adopt, Change::Adopt);
        let set: Change = serde_json::from_value(
            json!({"op": "details", "displayName": "Shop", "icon": "rocket"}),
        )
        .unwrap();
        assert_eq!(set, details(Some("Shop"), None, Some(ProjectIcon::Rocket)));
        assert!(
            serde_json::from_value::<Change>(json!({"op": "details", "icon": "unicorn"})).is_err()
        );
    }

    #[test]
    fn other_conventions_adopt_under_their_own_label() {
        let conventions = Conventions {
            project_label: "example.com/project".into(),
            display_name_annotation: "example.com/name".into(),
            ..Conventions::default()
        };
        let snapshot = Snapshot::default();
        let stored = shop(false);
        let request = |change| PlanRequest {
            changes: vec![change],
        };
        let input = Input {
            reads: &Reads {
                namespace: Some(&stored),
                ..Reads::default()
            },
            cluster: ClusterInputs {
                storage_classes: None,
                ..ClusterInputs::default()
            },
            ..Input::new(&snapshot, "2026-10-15T00:00:00Z")
        };
        let adopted = plan_with(input, &request(Change::Adopt), &conventions).unwrap();
        let (after, _) = applied(&adopted, &stored);
        assert_eq!(after["metadata"]["labels"]["example.com/project"], "true");
        assert!(after["metadata"]["labels"].get(LABEL).is_none());

        let named = Input {
            reads: &Reads {
                namespace: Some(&after),
                ..*input.reads
            },
            ..input
        };
        let change = details(Some("Shop"), None, None);
        let set = plan_with(named, &request(change), &conventions).unwrap();
        let (after, _) = applied(&set, &after);
        assert_eq!(after["metadata"]["annotations"]["example.com/name"], "Shop");
        // Zeabur's own label is not a project under these conventions.
        assert_eq!(
            plan_with(
                input,
                &request(details(Some("Shop"), None, None)),
                &conventions
            )
            .unwrap_err()
            .code,
            "not_adopted"
        );
        let zeaburs = shop(true);
        let theirs = Input {
            reads: &Reads {
                namespace: Some(&zeaburs),
                ..*input.reads
            },
            ..input
        };
        assert_eq!(
            plan_with(
                theirs,
                &request(details(Some("Shop"), None, None)),
                &conventions
            )
            .unwrap_err()
            .code,
            "not_adopted"
        );
    }

    fn create(
        name: &str,
        existing: Option<&Value>,
        display_name: Option<&str>,
    ) -> Result<Plan, PlanError> {
        let snapshot = Snapshot {
            namespace: name.to_owned(),
            ..Snapshot::default()
        };
        plan(
            Input {
                reads: &Reads {
                    namespace: existing,
                    ..Reads::default()
                },
                ..Input::new(&snapshot, "2026-10-23T00:00:00Z")
            },
            &PlanRequest {
                changes: vec![Change::CreateProject {
                    display_name: display_name.map(str::to_owned),
                }],
            },
        )
    }

    #[test]
    fn a_new_project_enforces_baseline_warns_restricted_and_has_a_default_account_without_token() {
        let plan = create("my-app", None, Some("  My app ")).unwrap();
        let account = plan
            .objects
            .iter()
            .find(|o| o.target.plural == "serviceaccounts")
            .expect("a ServiceAccount");
        assert_eq!(account.target.name, "default");
        let Write::Apply {
            uid: None, body, ..
        } = &account.write
        else {
            panic!("the account is applied, made by Kubernetes or not");
        };
        assert_eq!(body["automountServiceAccountToken"], false);
        let object = &plan.objects[0];
        assert_eq!(object.target.plural, "namespaces");
        assert!(!object.target.namespaced());
        let Write::Create { body, .. } = &object.write else {
            panic!("a new Namespace is created");
        };
        assert_eq!(
            body,
            &json!({"apiVersion": "v1", "kind": "Namespace", "metadata": {
                "name": "my-app",
                "labels": {
                    LABEL: "true",
                    "pod-security.kubernetes.io/enforce": "baseline",
                    "pod-security.kubernetes.io/audit": "baseline",
                    "pod-security.kubernetes.io/warn": "restricted",
                },
                "annotations": {"zeabur.com/display-name": "My app"}
            }})
        );
        assert_eq!(object.target.plural, "namespaces");
        let unnamed = create("my-app", None, Some(" ")).unwrap();
        let Write::Create { body, .. } = &unnamed.objects[0].write else {
            panic!("a new Namespace is created");
        };
        assert!(body["metadata"].get("annotations").is_none(), "{body}");
    }

    #[test]
    fn a_database_name_changes_one_annotation_of_the_operators_object() {
        let clusters = ResourceRef {
            group: "postgresql.cnpg.io".to_owned(),
            version: "v1".to_owned(),
            resource: "clusters".to_owned(),
        };
        let stored = json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "pg", "namespace": "shop", "resourceVersion": "7",
                "annotations": {"owner": "web-team"}},
            "spec": {"instances": 3}
        });
        let rename = |stored: &Value, to: Option<&str>| {
            let reads = [Fetched {
                resource: clusters.clone(),
                name: "pg".to_owned(),
                object: stored.clone(),
            }];
            plan(
                Input {
                    reads: &Reads {
                        objects: &reads,
                        ..Reads::default()
                    },
                    ..Input::new(&Snapshot::default(), "2026-10-15T00:00:00Z")
                },
                &PlanRequest {
                    changes: vec![Change::SetRootDisplayName {
                        resource: clusters.clone(),
                        name: "pg".to_owned(),
                        display_name: to.map(ToOwned::to_owned),
                    }],
                },
            )
        };
        let written = |plan: &Plan, stored: &Value| {
            let [object] = plan.objects.as_slice() else {
                panic!("one object is written");
            };
            let Write::Patch { operations, .. } = &object.write else {
                panic!("the object is patched");
            };
            apply_patch(stored, operations).unwrap()
        };
        let named = written(&rename(&stored, Some(" Orders ")).unwrap(), &stored);
        only(
            &stored,
            &named,
            "annotations",
            "zeabur.com/display-name",
            Some("Orders"),
        );
        assert_eq!(written(&rename(&named, None).unwrap(), &named), stored);
        assert_eq!(
            rename(&stored, Some(&"x".repeat(200))).unwrap_err().code,
            "display_name_too_long"
        );
    }

    #[test]
    fn a_new_project_gets_its_network_policy_once_the_platform_is_labelled() {
        let snapshot = Snapshot {
            namespace: "my-app".to_owned(),
            ..Snapshot::default()
        };
        let plan = plan(
            Input {
                cluster: ClusterInputs {
                    platform_namespaces: Some(true),
                    ..ClusterInputs::default()
                },
                ..Input::new(&snapshot, "2026-10-26T00:00:00Z")
            },
            &PlanRequest {
                changes: vec![Change::CreateProject { display_name: None }],
            },
        )
        .unwrap();
        let policy = plan
            .objects
            .iter()
            .find(|o| o.target.plural == "networkpolicies")
            .expect("a NetworkPolicy");
        let Write::Create { body, .. } = &policy.write else {
            panic!("the policy is created");
        };
        assert_eq!(
            body,
            &serde_json::to_value(zeabur_model::kernel::isolation::project_policy("my-app"))
                .unwrap()
        );
        // Without the label nothing tells which namespaces to let in: no policy.
        let unlabelled = create("my-app", None, None).unwrap();
        assert!(
            unlabelled
                .objects
                .iter()
                .all(|o| o.target.plural != "networkpolicies")
        );
    }

    #[test]
    fn a_new_project_is_refused_for_a_taken_kept_or_invalid_name() {
        let taken = create("shop", Some(&shop(false)), None).unwrap_err();
        assert_eq!(
            (taken.kind, taken.code.as_str()),
            (ErrorKind::Conflict, "namespace_exists")
        );
        let kept = create("kube-tools", None, None).unwrap_err();
        assert_eq!(kept.kind, ErrorKind::SystemNamespace);
        for name in ["My-App", "-app", "a_b", ""] {
            let error = create(name, None, None).unwrap_err();
            assert_eq!(error.code, "invalid_project_name", "{name}");
        }
        let long = "x".repeat(200);
        assert_eq!(
            create("app", None, Some(&long)).unwrap_err().code,
            "display_name_too_long"
        );
        let snapshot = Snapshot {
            namespace: "app".to_owned(),
            ..Snapshot::default()
        };
        let mixed = plan(
            Input::new(&snapshot, "2026-10-23T00:00:00Z"),
            &PlanRequest {
                changes: vec![Change::CreateProject { display_name: None }, Change::Adopt],
            },
        )
        .unwrap_err();
        assert_eq!(mixed.code, "create_project_alone");
        let read: Change =
            serde_json::from_value(json!({"op": "createProject", "displayName": "App"})).unwrap();
        assert_eq!(
            read,
            Change::CreateProject {
                display_name: Some("App".to_owned())
            }
        );
    }
}
