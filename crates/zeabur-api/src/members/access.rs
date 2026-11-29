//! Members' rights in projects: RBAC bindings to the chart's member roles.
//!
//! An admin is a member whose `User` is an admin account (see the parent module). Everyone
//! else gets, per project, a `RoleBinding` named `zeabur-member-<username>` in that project's
//! namespace to the `ClusterRole` `zeabur-project-developer` or `zeabur-project-viewer`, for the
//! user `zeabur:<username>`, and one `ClusterRoleBinding` of the same name to `zeabur-member`
//! (node names and status, every project's name). Zeabur Identity gives no group to every user
//! (a token's groups are the `User`'s `spec.groups` only), and `system:authenticated` would also
//! grant the baseline to every service account, so the baseline is bound per user.
//!
//! Each binding carries the label [`MEMBER_LABEL`] with the user name, which is how Zeabur finds
//! them again: a role change replaces the binding (its `roleRef` cannot change [k8s-roleref]),
//! and removing a member deletes them. Writes go as the person, so creating a binding needs the
//! rights it grants or `bind` on the role [k8s-escalation]: in practice an admin with admin
//! rights in use.
//!
//! An API token gets the same bindings as a member ([`Holder::Token`]), named
//! `zeabur-api-token-<name>`, labelled [`TOKEN_LABEL`], for its ServiceAccount in
//! [`API_TOKENS_NAMESPACE`]. A token is never an admin: admins sign in with passkeys only.
//!
//! A holder who is a Developer in at least one project also gets a `RoleBinding` named
//! `zeabur-registry-<binding>` in the build registry's namespace to [`REGISTRY_ROLE`], so
//! `zeaburctl up` can forward a port to the registry. Images are not separated by project:
//! nodes pull without credentials, and a Developer can already run another project's image. A
//! push still needs the token a `Build` issues for its own repository.
//!
//! [k8s-roleref]: https://kubernetes.io/docs/reference/access-authn-authz/rbac/#clusterrolebinding-example
//! [k8s-escalation]: https://kubernetes.io/docs/reference/access-authn-authz/rbac/#restrictions-on-role-binding-creation-or-update

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use zeabur_core::names::{API_TOKENS_NAMESPACE, admin_only_namespace};
use zeabur_kube::k8s_openapi::api::rbac::v1::{ClusterRoleBinding, RoleBinding, RoleRef, Subject};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ClusterError, DynamicObject, ObjectTarget, ResourceRef};

use super::USER_PREFIX;
use crate::error::{ApiError, list_read, read_problem};

/// Label naming the member a binding is for.
pub const MEMBER_LABEL: &str = "zeabur.com/member";
/// Label naming the API token a binding is for.
pub const TOKEN_LABEL: &str = zeabur_plan::api_token::LABEL;
/// The `ClusterRole` every member gets.
pub const BASELINE_ROLE: &str = "zeabur-member";
/// The `ClusterRole` that lets a Developer forward a port to the build registry, bound in its
/// namespace only.
pub const REGISTRY_ROLE: &str = "zeabur-registry-client";
pub(crate) const RBAC_GROUP: &str = "rbac.authorization.k8s.io";
const RBAC_VERSION: &str = "rbac.authorization.k8s.io/v1";
const MANAGED_BY: &str = "app.kubernetes.io/managed-by";

/// What a member may do in one project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ProjectRole {
    /// Deploys, changes variables, restarts, reads logs and Secrets, opens terminals, backs up
    /// and restores volumes with K8up.
    Developer,
    /// Reads status and events.
    Viewer,
}

impl ProjectRole {
    /// The roles a member can be given, in the order to offer them.
    pub const ALL: [Self; 2] = [Self::Developer, Self::Viewer];
    /// The role a new member gets in a project unless another is chosen.
    pub const DEFAULT: Self = Self::Developer;

    /// The chart's `ClusterRole`.
    #[must_use]
    pub const fn cluster_role(self) -> &'static str {
        match self {
            Self::Developer => "zeabur-project-developer",
            Self::Viewer => "zeabur-project-viewer",
        }
    }

    fn of_cluster_role(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|role| role.cluster_role() == name)
    }
}

/// A member's role in a project.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectGrant {
    /// The project (its namespace).
    pub project: String,
    /// The role there.
    pub role: ProjectRole,
}

/// Who Zeabur binds roles to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Holder {
    /// A member, by user name: the user `zeabur:<username>`.
    Member(String),
    /// An API token, by name: its ServiceAccount in [`API_TOKENS_NAMESPACE`].
    Token(String),
}

impl Holder {
    /// A member.
    #[must_use]
    pub fn member(username: &str) -> Self {
        Self::Member(username.to_owned())
    }

    /// An API token.
    #[must_use]
    pub fn token(name: &str) -> Self {
        Self::Token(name.to_owned())
    }

    /// The name of every binding Zeabur makes for this holder.
    #[must_use]
    pub fn binding_name(&self) -> String {
        match self {
            Self::Member(username) => format!("zeabur-member-{username}"),
            Self::Token(name) => format!("zeabur-api-token-{name}"),
        }
    }

    /// The name of the holder's binding in the build registry's namespace. Its prefix is not one
    /// of [`Self::binding_name`]'s, so it is never read as a project binding.
    #[must_use]
    pub fn registry_binding_name(&self) -> String {
        format!("zeabur-registry-{}", self.binding_name())
    }

    fn metadata(&self, name: String, namespace: Option<&str>) -> ObjectMeta {
        let (label, value) = match self {
            Self::Member(username) => (MEMBER_LABEL, username),
            Self::Token(name) => (TOKEN_LABEL, name),
        };
        ObjectMeta {
            name: Some(name),
            namespace: namespace.map(str::to_owned),
            labels: Some(BTreeMap::from([
                (MANAGED_BY.to_owned(), "zeabur".to_owned()),
                (label.to_owned(), value.clone()),
            ])),
            ..ObjectMeta::default()
        }
    }

    fn subjects(&self) -> Vec<Subject> {
        let subject = match self {
            Self::Member(username) => Subject {
                api_group: Some(RBAC_GROUP.to_owned()),
                kind: "User".to_owned(),
                name: format!("{USER_PREFIX}{username}"),
                namespace: None,
            },
            Self::Token(name) => Subject {
                api_group: None,
                kind: "ServiceAccount".to_owned(),
                name: name.clone(),
                namespace: Some(API_TOKENS_NAMESPACE.to_owned()),
            },
        };
        vec![subject]
    }
}

fn role_ref(name: &str) -> RoleRef {
    RoleRef {
        api_group: RBAC_GROUP.to_owned(),
        kind: "ClusterRole".to_owned(),
        name: name.to_owned(),
    }
}

/// The `RoleBinding` that gives `holder` `role` in `project`.
#[must_use]
pub fn role_binding(project: &str, holder: &Holder, role: ProjectRole) -> RoleBinding {
    RoleBinding {
        metadata: holder.metadata(holder.binding_name(), Some(project)),
        role_ref: role_ref(role.cluster_role()),
        subjects: Some(holder.subjects()),
    }
}

/// The `ClusterRoleBinding` that gives `holder` the baseline.
#[must_use]
pub fn baseline_binding(holder: &Holder) -> ClusterRoleBinding {
    ClusterRoleBinding {
        metadata: holder.metadata(holder.binding_name(), None),
        role_ref: role_ref(BASELINE_ROLE),
        subjects: Some(holder.subjects()),
    }
}

/// The `RoleBinding` that lets `holder` forward a port to the build registry in `namespace`.
#[must_use]
pub fn registry_binding(namespace: &str, holder: &Holder) -> RoleBinding {
    RoleBinding {
        metadata: holder.metadata(holder.registry_binding_name(), Some(namespace)),
        role_ref: role_ref(REGISTRY_ROLE),
        subjects: Some(holder.subjects()),
    }
}

/// Whether a holder with `wanted` reaches the build registry: a Developer in any project.
pub(crate) fn reaches_registry(wanted: &[ProjectGrant]) -> bool {
    wanted
        .iter()
        .any(|grant| grant.role == ProjectRole::Developer)
}

/// A project binding Zeabur made, as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Binding {
    pub(crate) holder: Holder,
    pub(crate) project: String,
    /// `None`: it names another role (edited by hand), so it is replaced like a changed one.
    pub(crate) role: Option<ProjectRole>,
    pub(crate) uid: Option<String>,
}

fn rolebindings() -> ResourceRef {
    ResourceRef::new(RBAC_GROUP, "v1", "rolebindings", "RoleBinding")
}

/// The bindings among `objects` that Zeabur made for a member: labelled and named as it names
/// them, so a binding someone else labels is not taken for one.
pub(crate) fn bindings_of(objects: Vec<DynamicObject>) -> Vec<Binding> {
    let mut bindings: Vec<Binding> = objects
        .into_iter()
        .filter_map(|object| {
            let labels = object.metadata.labels.as_ref()?;
            let holder = if let Some(username) = labels.get(MEMBER_LABEL) {
                Holder::member(username)
            } else {
                Holder::token(labels.get(TOKEN_LABEL)?)
            };
            if object.metadata.name.as_deref() != Some(holder.binding_name().as_str()) {
                return None;
            }
            let role = object
                .data
                .pointer("/roleRef")
                .filter(|r| r.get("kind").and_then(Value::as_str) == Some("ClusterRole"))
                .and_then(|r| r.get("name"))
                .and_then(Value::as_str)
                .and_then(ProjectRole::of_cluster_role);
            Some(Binding {
                project: object.metadata.namespace?,
                uid: object.metadata.uid,
                holder,
                role,
            })
        })
        .collect();
    bindings.sort_by(|a, b| (&a.holder, &a.project).cmp(&(&b.holder, &b.project)));
    bindings
}

/// Every member's project bindings; `None` when the RBAC API is not served.
pub(crate) async fn read(cluster: &dyn Cluster) -> Result<Option<Vec<Binding>>, ClusterError> {
    Ok(cluster
        .list_objects(&rolebindings(), None)
        .await?
        .map(bindings_of))
}

/// The refusal key of the read, as `unreadable` names it.
pub(crate) fn key() -> String {
    format!("rolebindings.{RBAC_GROUP}")
}

/// Each member's projects, from `bindings`; a binding to another role is left out.
pub(crate) fn grants_by_member(bindings: &[Binding]) -> BTreeMap<String, Vec<ProjectGrant>> {
    let mut grants: BTreeMap<String, Vec<ProjectGrant>> = BTreeMap::new();
    for binding in bindings {
        if let (Holder::Member(username), Some(role)) = (&binding.holder, binding.role) {
            grants
                .entry(username.clone())
                .or_default()
                .push(ProjectGrant {
                    project: binding.project.clone(),
                    role,
                });
        }
    }
    grants
}

/// `holder`'s projects, from `bindings`; a binding to another role is left out.
pub(crate) fn grants_of(bindings: &[Binding], holder: &Holder) -> Vec<ProjectGrant> {
    bindings
        .iter()
        .filter(|binding| binding.holder == *holder)
        .filter_map(|binding| {
            Some(ProjectGrant {
                project: binding.project.clone(),
                role: binding.role?,
            })
        })
        .collect()
}

/// One write towards a member's wanted projects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    Delete(Binding),
    Create(ProjectGrant),
}

/// The writes that take `holder`'s `current` bindings to `wanted`: deletions first, so a failure
/// half-way leaves fewer rights, never more.
pub(crate) fn steps(holder: &Holder, current: &[Binding], wanted: &[ProjectGrant]) -> Vec<Step> {
    let mine: Vec<&Binding> = current.iter().filter(|b| b.holder == *holder).collect();
    let deletes = mine
        .iter()
        .filter(|binding| {
            !wanted
                .iter()
                .any(|w| w.project == binding.project && Some(w.role) == binding.role)
        })
        .map(|binding| Step::Delete((*binding).clone()));
    let creates = wanted
        .iter()
        .filter(|grant| {
            !mine
                .iter()
                .any(|b| b.project == grant.project && b.role == Some(grant.role))
        })
        .map(|grant| Step::Create(grant.clone()));
    deletes.chain(creates).collect()
}

/// The wanted projects, checked: each a namespace name, each once.
pub(crate) fn check(projects: &[ProjectGrant]) -> Result<Vec<ProjectGrant>, String> {
    let mut seen = BTreeMap::new();
    for grant in projects {
        if !zeabur_core::dns::is_dns_label(&grant.project) {
            return Err(format!("{:?} is not a project's name.", grant.project));
        }
        if let Some(holds) = admin_only_namespace(&grant.project) {
            return Err(format!(
                "{} holds {holds}, which only cluster administrators may use.",
                grant.project
            ));
        }
        if seen.insert(grant.project.clone(), grant.role).is_some() {
            return Err(format!("{} is named twice.", grant.project));
        }
    }
    Ok(seen
        .into_iter()
        .map(|(project, role)| ProjectGrant { project, role })
        .collect())
}

pub(crate) fn target(kind: &str, namespace: &str, name: &str) -> ObjectTarget {
    ObjectTarget {
        api_version: RBAC_VERSION.to_owned(),
        kind: kind.to_owned(),
        plural: format!("{}s", kind.to_lowercase()),
        namespace: namespace.to_owned(),
        name: name.to_owned(),
    }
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
        read_problem(
            error,
            &format!("the RoleBindings of {whose}"),
            list_read(RBAC_GROUP, "rolebindings", None),
        )
    })?;
    Ok(bindings
        .unwrap_or_default()
        .into_iter()
        .filter(|b| b.holder == *holder)
        .collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use serde_json::json;
    use zeabur_core::names::{
        ANNOTATION_DESCRIPTION, ANNOTATION_DISPLAY_NAME, ANNOTATION_ICON, LABEL_PROJECT,
        MANAGE_VERB,
    };

    use super::*;

    fn binding(username: &str, project: &str, role: Option<ProjectRole>) -> Binding {
        Binding {
            holder: Holder::member(username),
            project: project.to_owned(),
            role,
            uid: Some(format!("uid-{project}")),
        }
    }

    fn value(object: impl Serialize) -> Value {
        serde_json::to_value(object).unwrap()
    }

    fn grant(project: &str, role: ProjectRole) -> ProjectGrant {
        ProjectGrant {
            project: project.to_owned(),
            role,
        }
    }

    #[test]
    fn a_binding_names_the_user_as_kubernetes_sees_them_and_carries_the_member_label() {
        let object = value(role_binding(
            "shop",
            &Holder::member("ada"),
            ProjectRole::Viewer,
        ));
        assert_eq!(object["metadata"]["name"], "zeabur-member-ada");
        assert_eq!(object["metadata"]["namespace"], "shop");
        assert_eq!(object["metadata"]["labels"][MEMBER_LABEL], "ada");
        assert_eq!(object["roleRef"]["name"], "zeabur-project-viewer");
        assert_eq!(object["subjects"][0]["kind"], "User");
        assert_eq!(object["subjects"][0]["name"], "zeabur:ada");
        let baseline = value(baseline_binding(&Holder::member("ada")));
        assert_eq!(baseline["kind"], "ClusterRoleBinding");
        assert_eq!(baseline["metadata"].get("namespace"), None);
        assert_eq!(baseline["roleRef"]["name"], BASELINE_ROLE);
    }

    #[test]
    fn a_token_binding_names_its_service_account_in_the_token_namespace() {
        let token = Holder::token("ci");
        let object = value(role_binding("shop", &token, ProjectRole::Developer));
        assert_eq!(object["metadata"]["name"], "zeabur-api-token-ci");
        assert_eq!(object["metadata"]["labels"][TOKEN_LABEL], "ci");
        assert_eq!(object["metadata"]["labels"].get(MEMBER_LABEL), None);
        assert_eq!(
            object["subjects"],
            json!([{"kind": "ServiceAccount", "name": "ci", "namespace": API_TOKENS_NAMESPACE}])
        );
        assert_eq!(
            value(baseline_binding(&token))["roleRef"]["name"],
            BASELINE_ROLE
        );
        let read = bindings_of(vec![serde_json::from_value(object).unwrap()]);
        assert_eq!(read[0].holder, token);
        assert_eq!(read[0].role, Some(ProjectRole::Developer));
        assert!(
            grants_by_member(&read).is_empty(),
            "a token is not a member"
        );
        assert_eq!(
            grants_of(&read, &token),
            [grant("shop", ProjectRole::Developer)]
        );
    }

    #[test]
    fn only_bindings_named_and_labelled_as_zeabur_makes_them_are_read() {
        let object = |name: &str, label: &str, role: &str| -> DynamicObject {
            serde_json::from_value(json!({
                "apiVersion": RBAC_VERSION, "kind": "RoleBinding",
                "metadata": {"name": name, "namespace": "shop", "labels": {MEMBER_LABEL: label}},
                "roleRef": {"apiGroup": RBAC_GROUP, "kind": "ClusterRole", "name": role},
                "subjects": [],
            }))
            .unwrap()
        };
        let read = bindings_of(vec![
            object("zeabur-member-ada", "ada", "zeabur-project-developer"),
            object("someone-elses", "ada", "zeabur-project-developer"),
            object("zeabur-member-bob", "bob", "admin"),
        ]);
        assert_eq!(
            read.iter()
                .map(|b| (b.holder.clone(), b.role))
                .collect::<Vec<_>>(),
            [
                (Holder::member("ada"), Some(ProjectRole::Developer)),
                (Holder::member("bob"), None)
            ]
        );
        let grants = grants_by_member(&read);
        assert_eq!(grants["ada"], [grant("shop", ProjectRole::Developer)]);
        assert!(!grants.contains_key("bob"));
    }

    #[test]
    fn a_changed_role_is_deleted_and_created_again_and_deletions_come_first() {
        let current = [
            binding("ada", "shop", Some(ProjectRole::Viewer)),
            binding("ada", "blog", Some(ProjectRole::Developer)),
            binding("ada", "old", Some(ProjectRole::Viewer)),
            binding("bob", "shop", Some(ProjectRole::Viewer)),
        ];
        let wanted = [
            grant("blog", ProjectRole::Developer),
            grant("new", ProjectRole::Viewer),
            grant("shop", ProjectRole::Developer),
        ];
        assert_eq!(
            steps(&Holder::member("ada"), &current, &wanted),
            [
                Step::Delete(binding("ada", "shop", Some(ProjectRole::Viewer))),
                Step::Delete(binding("ada", "old", Some(ProjectRole::Viewer))),
                Step::Create(grant("new", ProjectRole::Viewer)),
                Step::Create(grant("shop", ProjectRole::Developer)),
            ]
        );
        assert_eq!(
            steps(&Holder::member("ada"), &current, &[]),
            [
                Step::Delete(binding("ada", "shop", Some(ProjectRole::Viewer))),
                Step::Delete(binding("ada", "blog", Some(ProjectRole::Developer))),
                Step::Delete(binding("ada", "old", Some(ProjectRole::Viewer))),
            ]
        );
        assert_eq!(steps(&Holder::member("cy"), &current, &[]), []);
    }

    #[test]
    fn projects_are_names_each_given_once() {
        assert!(check(&[grant("Shop", ProjectRole::Viewer)]).is_err());
        assert!(check(&[grant("zeabur-node-shell", ProjectRole::Viewer)]).is_err());
        assert!(check(&[grant(API_TOKENS_NAMESPACE, ProjectRole::Viewer)]).is_err());
        assert!(
            check(&[
                grant("shop", ProjectRole::Viewer),
                grant("shop", ProjectRole::Developer)
            ])
            .is_err()
        );
        assert_eq!(
            check(&[
                grant("shop", ProjectRole::Viewer),
                grant("blog", ProjectRole::Developer)
            ])
            .unwrap()[0]
                .project,
            "blog"
        );
    }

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
        assert!(!allows(developer, "create", "buildruns.builder.zeabur.com"));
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
            "['{ANNOTATION_DISPLAY_NAME}', '{ANNOTATION_DESCRIPTION}', '{ANNOTATION_ICON}']"
        );
        assert!(policy.contains(&details), "{details}");
        assert!(policy.contains(&format!(".check('{MANAGE_VERB}')")));
        assert!(!policy.contains(LABEL_PROJECT));
    }
}
