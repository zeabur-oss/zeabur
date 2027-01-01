//! Members' rights in projects: RBAC bindings to the chart's member roles.
//!
//! An admin is a member whose `User` is an admin account (see the parent module). Everyone
//! else gets, per project, a `RoleBinding` named `zeabur-member-<username>:<role>` in that
//! project's namespace to the `ClusterRole` `zeabur-project-developer` or
//! `zeabur-project-viewer`, for the user `zeabur:<username>`, and one `ClusterRoleBinding` named
//! `zeabur-member-<username>` to `zeabur-member` (node names and status, every project's name).
//! Zeabur Identity gives no group to every user (a token's groups are the `User`'s `spec.groups`
//! only), and `system:authenticated` would also grant the baseline to every service account, so the
//! baseline is bound per user.
//!
//! Each binding carries the label [`MEMBER_LABEL`] with the user name, which is how Zeabur finds
//! them again, whatever their names. A `roleRef` cannot change [k8s-roleref], so a role change
//! creates the new binding, then deletes the old one: a refused create leaves the old role, and
//! in between the member has the larger of the two. Writes go as the person, so creating a binding
//! needs the rights it grants or `bind` on the role [k8s-escalation]: in practice an admin with
//! admin rights in use.
//!
//! An API token gets the same project bindings as a member ([`Holder::Token`]), named
//! `zeabur-api-token-<name>:<role>`, labelled [`TOKEN_LABEL`], for its ServiceAccount in
//! `API_TOKENS_NAMESPACE`. The chart binds the baseline to the group that every ServiceAccount of
//! that namespace is in [k8s-sa-groups]. A token is never an admin: admins sign in with passkeys
//! only.
//!
//! A holder who is a Developer in at least one project also gets a `RoleBinding` named
//! `zeabur-registry-<binding>` in the build registry's namespace to [`REGISTRY_ROLE`], so
//! `zeaburctl up` can forward a port to the registry. Images are not separated by project:
//! nodes pull without credentials, and a Developer can already run another project's image. A
//! push still needs the token a `Build` issues for its own repository.
//!
//! [k8s-roleref]: https://kubernetes.io/docs/reference/access-authn-authz/rbac/#clusterrolebinding-example
//! [k8s-sa-groups]: https://kubernetes.io/docs/reference/access-authn-authz/rbac/#referring-to-subjects
//! [k8s-escalation]: https://kubernetes.io/docs/reference/access-authn-authz/rbac/#restrictions-on-role-binding-creation-or-update

use zeabur_core::problem::Denied;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, ResourceRef};
use zeabur_plan::members::RoleBinding;
pub use zeabur_plan::members::{
    BASELINE_ROLE, Binding, Holder, MEMBER_LABEL, ProjectGrant, ProjectRole, RBAC_GROUP,
    REGISTRY_ROLE, Step, TOKEN_LABEL, baseline_binding, bindings_of, check, grants_by_member,
    grants_of, reaches_registry, registry_binding, role_binding, steps,
};

use crate::error::{ApiError, read_problem};

fn rolebindings() -> ResourceRef {
    ResourceRef::of::<RoleBinding>()
}

/// Every member's project bindings; `None` when the RBAC API is not served.
pub(crate) async fn read(cluster: &dyn Cluster) -> Result<Option<Vec<Binding>>, ClusterError> {
    Ok(cluster
        .list_objects(&rolebindings(), None)
        .await?
        .map(|objects| {
            bindings_of(
                objects
                    .into_iter()
                    .filter_map(|o| o.try_parse().ok())
                    .collect(),
            )
        }))
}

/// The request [`read`] makes.
pub(crate) fn request() -> Denied {
    rolebindings().listed_in(None)
}

/// Reads `holder`'s project bindings, or the problem that names the read refused.
pub(crate) async fn bindings_for(
    cluster: &dyn Cluster,
    holder: &Holder,
) -> Result<Vec<Binding>, ApiError> {
    let bindings = read(cluster).await.map_err(|error| {
        let whose = match holder {
            Holder::Member(username) => username.clone(),
            Holder::Token(name) => format!("API token {name}"),
        };
        read_problem(error, &format!("the RoleBindings of {whose}"), request())
    })?;
    Ok(bindings
        .unwrap_or_default()
        .into_iter()
        .filter(|b| b.holder == *holder)
        .collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;

    use serde::Deserialize;
    use zeabur_core::names::{
        ANNOTATION_DESCRIPTION, ANNOTATION_DISPLAY_NAME, ANNOTATION_ICON,
        ANNOTATION_SKIPPED_SUGGESTIONS, LABEL_PROJECT, MANAGE_VERB,
    };

    use super::*;

    #[derive(Clone, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct Rule {
        api_groups: Vec<String>,
        resources: Vec<String>,
        verbs: Vec<String>,
    }

    /// The chart's rule sets, by name.
    fn rule_sets() -> BTreeMap<String, Vec<Rule>> {
        let file = include_str!("../../../../deploy/chart/zeabur/files/member-roles.yaml");
        serde_saphyr::from_str(file).unwrap()
    }

    /// The rule sets each aggregated role gathers.
    fn gathered() -> BTreeMap<String, Vec<String>> {
        let file = include_str!("../../../../deploy/chart/zeabur/files/member-role-sets.yaml");
        serde_saphyr::from_str(file).unwrap()
    }

    /// The roles Zeabur binds, with their rules once Kubernetes has aggregated them.
    pub(crate) fn roles() -> BTreeMap<String, Vec<Rule>> {
        let mut sets = rule_sets();
        let gathered = gathered();
        for name in gathered.values().flatten() {
            assert!(sets.contains_key(name), "{name} is not a rule set");
        }
        let mut bound: BTreeMap<String, Vec<Rule>> = gathered
            .iter()
            .map(|(role, names)| {
                let rules = names.iter().flat_map(|n| sets[n].clone()).collect();
                (role.clone(), rules)
            })
            .collect();
        sets.retain(|name, _| !gathered.values().flatten().any(|n| n == name));
        bound.extend(sets);
        bound
    }

    /// Whether the chart's `rules` name `verb` on `resource` (`plural.group`). This reads the
    /// chart's own files; what a person may do is kube-apiserver's answer.
    fn allows(rules: &[Rule], verb: &str, resource: &str) -> bool {
        let (resource, group) = resource.split_once('.').unwrap_or((resource, ""));
        let has = |values: &[String], wanted: &str| values.iter().any(|v| v == "*" || v == wanted);
        rules.iter().any(|r| {
            has(&r.verbs, verb) && has(&r.api_groups, group) && has(&r.resources, resource)
        })
    }

    /// What a project page lists (`namespace_objects`, events, releases).
    const PROJECT_READS: &[&str] = &[
        "deployments.apps",
        "statefulsets.apps",
        "daemonsets.apps",
        "replicasets.apps",
        "controllerrevisions.apps",
        "jobs.batch",
        "cronjobs.batch",
        "pods",
        "services",
        "configmaps",
        "persistentvolumeclaims",
        "ingresses.networking.k8s.io",
        "networkpolicies.networking.k8s.io",
        "httproutes.gateway.networking.k8s.io",
        "events.events.k8s.io",
    ];

    #[test]
    fn the_chart_ships_the_roles_zeabur_binds_with_no_wildcard() {
        let roles = roles();
        let names: Vec<&str> = roles.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            [
                BASELINE_ROLE,
                ProjectRole::Developer.cluster_role(),
                ProjectRole::Viewer.cluster_role(),
                REGISTRY_ROLE,
            ]
        );
        for (name, role) in &roles {
            for rule in role {
                for value in rule
                    .verbs
                    .iter()
                    .chain(&rule.api_groups)
                    .chain(&rule.resources)
                {
                    assert_ne!(value, "*", "{name}");
                }
            }
        }
    }

    #[test]
    fn both_project_roles_read_what_a_project_page_lists_and_only_developers_change_it() {
        let roles = roles();
        let developer = &roles[ProjectRole::Developer.cluster_role()];
        let viewer = &roles[ProjectRole::Viewer.cluster_role()];
        for resource in PROJECT_READS {
            assert!(allows(viewer, "list", resource), "viewer lists {resource}");
            assert!(
                allows(developer, "list", resource),
                "developer lists {resource}"
            );
        }
        assert!(!allows(viewer, "get", "pods/log"), "viewers read no logs");
        assert!(allows(developer, "get", "pods/log"));
        for (verb, resource) in [
            ("patch", "deployments.apps"),
            ("delete", "pods"),
            ("create", "configmaps"),
            ("patch", "services"),
            ("create", "httproutes.gateway.networking.k8s.io"),
        ] {
            assert!(
                allows(developer, verb, resource),
                "developer {verb} {resource}"
            );
            assert!(!allows(viewer, verb, resource), "viewer {verb} {resource}");
        }
    }

    #[test]
    fn developers_change_databases_and_object_storage_and_viewers_only_see_them() {
        let roles = roles();
        let developer = &roles[ProjectRole::Developer.cluster_role()];
        let viewer = &roles[ProjectRole::Viewer.cluster_role()];
        let changed = [
            // The catalog's templates give each its own.
            "serviceaccounts",
            "clusters.postgresql.cnpg.io",
            "backups.postgresql.cnpg.io",
            "scheduledbackups.postgresql.cnpg.io",
            "objectstores.barmancloud.cnpg.io",
            "perconaservermongodbs.psmdb.percona.com",
            "perconaservermongodbbackups.psmdb.percona.com",
            "perconaservermongodbrestores.psmdb.percona.com",
            "mysqlclusters.moco.cybozu.com",
            "backuppolicies.moco.cybozu.com",
            "mariadbs.k8s.mariadb.com",
            "backups.k8s.mariadb.com",
            "sqljobs.k8s.mariadb.com",
            "dragonflies.dragonflydb.io",
            "seaweeds.seaweed.seaweedfs.com",
            "buckets.seaweed.seaweedfs.com",
            "s3identities.seaweed.seaweedfs.com",
            "s3credentials.seaweed.seaweedfs.com",
            "s3policies.seaweed.seaweedfs.com",
            "s3policybindings.seaweed.seaweedfs.com",
        ];
        let restores = "restores.k8s.mariadb.com";
        let shown = "mongodbcommunity.mongodbcommunity.mongodb.com";
        for resource in changed.iter().chain([&restores, &shown]) {
            for verb in ["get", "list", "watch"] {
                assert!(allows(viewer, verb, resource), "viewer {verb} {resource}");
                assert!(
                    allows(developer, verb, resource),
                    "developer {verb} {resource}"
                );
            }
        }
        for resource in changed {
            for verb in ["create", "update", "patch", "delete"] {
                assert!(
                    allows(developer, verb, resource),
                    "developer {verb} {resource}"
                );
                assert!(!allows(viewer, verb, resource), "viewer {verb} {resource}");
            }
        }
        for verb in ["create", "update", "patch", "delete"] {
            for role in [developer, viewer] {
                assert!(!allows(role, verb, restores), "{verb} {restores}");
            }
            let edits = matches!(verb, "update" | "patch");
            assert_eq!(
                allows(developer, verb, shown),
                edits,
                "developer {verb} {shown}"
            );
            assert!(!allows(viewer, verb, shown), "viewer {verb} {shown}");
        }
    }

    #[test]
    fn developers_back_up_and_restore_volumes_through_k8up_and_viewers_only_read() {
        let roles = roles();
        let developer = &roles[ProjectRole::Developer.cluster_role()];
        let viewer = &roles[ProjectRole::Viewer.cluster_role()];
        for resource in ["schedules.k8up.io", "backups.k8up.io", "podconfigs.k8up.io"] {
            assert!(allows(viewer, "list", resource), "viewer lists {resource}");
            assert!(
                allows(developer, "create", resource),
                "developer {resource}"
            );
            assert!(!allows(viewer, "create", resource), "viewer {resource}");
        }
        for verb in ["get", "list", "watch", "create", "delete"] {
            assert!(
                allows(developer, verb, "restores.k8up.io"),
                "developer {verb} restores"
            );
        }
        for verb in ["update", "patch", "deletecollection"] {
            assert!(
                !allows(developer, verb, "restores.k8up.io"),
                "developer {verb} restores"
            );
        }
        for verb in ["get", "list", "watch"] {
            assert!(
                allows(viewer, verb, "restores.k8up.io"),
                "viewer {verb} restores"
            );
        }
        for verb in ["create", "update", "patch", "delete"] {
            assert!(
                !allows(viewer, verb, "restores.k8up.io"),
                "viewer {verb} restores"
            );
        }
        for role in [developer, viewer] {
            assert!(!allows(role, "create", "prebackuppods.k8up.io"));
        }
    }

    /// The registry role holds what a port-forward to a Service needs, as `zeaburctl up` does
    /// it, and nothing that reads the namespace's objects.
    #[test]
    fn the_registry_role_forwards_a_port_and_reads_nothing_else() {
        let role = &roles()[REGISTRY_ROLE];
        for (verb, resource) in [
            ("get", "services"),
            ("list", "endpointslices.discovery.k8s.io"),
            ("get", "pods/portforward"),
            ("create", "pods/portforward"),
        ] {
            assert!(allows(role, verb, resource), "{verb} {resource}");
        }
        for (verb, resource) in [
            ("list", "services"),
            ("get", "pods"),
            ("list", "pods"),
            ("get", "secrets"),
            ("get", "configmaps"),
            ("create", "pods/exec"),
            ("create", "pods"),
            ("delete", "pods"),
        ] {
            assert!(!allows(role, verb, resource), "{verb} {resource}");
        }
    }

    #[test]
    fn no_member_role_reaches_velero() {
        for (name, role) in roles() {
            for resource in [
                "restores.velero.io",
                "backups.velero.io",
                "schedules.velero.io",
                "backupstoragelocations.velero.io",
            ] {
                for verb in ["get", "list", "create", "patch", "delete"] {
                    assert!(!allows(&role, verb, resource), "{name} {verb} {resource}");
                }
            }
        }
    }

    #[test]
    fn both_project_roles_see_builds_and_developers_deploy_from_git_and_build_again() {
        let roles = roles();
        let developer = &roles[ProjectRole::Developer.cluster_role()];
        let viewer = &roles[ProjectRole::Viewer.cluster_role()];
        for resource in ["builds.builder.zeabur.com", "buildruns.builder.zeabur.com"] {
            assert!(allows(viewer, "list", resource), "viewer lists {resource}");
            assert!(
                allows(developer, "list", resource),
                "developer lists {resource}"
            );
        }
        for verb in ["create", "patch", "delete"] {
            assert!(
                allows(developer, verb, "builds.builder.zeabur.com"),
                "{verb}"
            );
            assert!(!allows(viewer, verb, "builds.builder.zeabur.com"), "{verb}");
        }
        let runs = "buildruns.builder.zeabur.com";
        assert!(allows(developer, "create", runs) && !allows(viewer, "create", runs));
        for verb in ["patch", "delete"] {
            assert!(!allows(developer, verb, runs), "{verb}");
        }
    }

    #[test]
    fn secrets_shells_and_patching_the_namespace_are_developers_and_nobody_gets_rbac_or_kubelets() {
        let roles = roles();
        let sensitive = [
            ("list", "secrets"),
            ("get", "secrets"),
            ("create", "pods/exec"),
            ("get", "pods/exec"),
            ("create", "pods/attach"),
            ("get", "pods/portforward"),
            ("create", "pods/portforward"),
            ("patch", "pods/ephemeralcontainers"),
        ];
        for (name, role) in &roles {
            let developer = name == ProjectRole::Developer.cluster_role();
            for (verb, resource) in sensitive {
                // The registry role is bound in the registry's namespace only (see the module).
                let registry = name == REGISTRY_ROLE && resource == "pods/portforward";
                assert_eq!(
                    allows(role, verb, resource),
                    developer || registry,
                    "{name} {verb} {resource}"
                );
            }
            for verb in [
                "get", "create", "update", "patch", "delete", "bind", "escalate",
            ] {
                for resource in [
                    "roles.rbac.authorization.k8s.io",
                    "rolebindings.rbac.authorization.k8s.io",
                    "clusterroles.rbac.authorization.k8s.io",
                    "clusterrolebindings.rbac.authorization.k8s.io",
                ] {
                    assert!(!allows(role, verb, resource), "{name} {verb} {resource}");
                }
            }
            assert!(!allows(role, "get", "nodes/proxy"), "{name}");
            assert!(!allows(role, "impersonate", "users"), "{name}");
            assert!(!allows(role, "impersonate", "serviceaccounts"), "{name}");
            assert!(!allows(role, "create", "serviceaccounts/token"), "{name}");
            // The patch reaches only the project's own Namespace (RoleBinding), and the chart's
            // admission policy keeps it to the details without `zeabur-manage`.
            assert_eq!(allows(role, "patch", "namespaces"), developer, "{name}");
            for verb in [
                "create",
                "delete",
                "update",
                "deletecollection",
                MANAGE_VERB,
            ] {
                assert!(!allows(role, verb, "namespaces"), "{name} {verb}");
            }
        }
        let baseline = &roles[BASELINE_ROLE];
        for verb in ["get", "list"] {
            assert!(allows(baseline, verb, "nodes"));
            assert!(allows(baseline, verb, "namespaces"));
            assert!(allows(baseline, verb, "storageclasses.storage.k8s.io"));
        }
        assert!(allows(baseline, "get", "persistentvolumes"));
        assert!(!allows(baseline, "list", "persistentvolumes"));
        assert!(!allows(baseline, "list", "pods"));
    }

    #[test]
    fn the_namespace_policy_lets_through_exactly_the_details_and_the_manage_verb() {
        let policy =
            include_str!("../../../../deploy/chart/zeabur/templates/namespace-policy.yaml");
        let details = format!(
            "['{ANNOTATION_DISPLAY_NAME}', '{ANNOTATION_DESCRIPTION}', '{ANNOTATION_ICON}', '{ANNOTATION_SKIPPED_SUGGESTIONS}']"
        );
        assert!(policy.contains(&details), "{details}");
        assert!(policy.contains(&format!(".check('{MANAGE_VERB}')")));
        assert!(!policy.contains(LABEL_PROJECT));
    }

    #[test]
    fn the_user_prefix_is_the_one_zeabur_identity_names_its_users_with() {
        assert_eq!(
            zeabur_plan::members::USER_PREFIX,
            crate::members::USER_PREFIX
        );
    }
}
