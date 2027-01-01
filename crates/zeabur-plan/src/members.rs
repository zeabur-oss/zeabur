//! Members' rights in projects, and the changes to members, as the rules.
//!
//! An admin is a member whose `User` is an admin account. Everyone else gets, per project, a
//! `RoleBinding` named `zeabur-member-<username>:<role>` in that project's namespace to the
//! `ClusterRole` `zeabur-project-developer` or `zeabur-project-viewer`, for the user
//! `zeabur:<username>`, and one `ClusterRoleBinding` named `zeabur-member-<username>` to
//! `zeabur-member`. The baseline is bound per user because Zeabur Identity gives no group to
//! every user.
//!
//! Each binding carries the label [`MEMBER_LABEL`] with the user name, which is how Zeabur finds
//! them again, whatever their names. A `roleRef` cannot change, so a role change creates the new
//! binding, then deletes the old one: a refused create leaves the old role.
//!
//! An API token gets the same project bindings as a member ([`Holder::Token`]), named
//! `zeabur-api-token-<name>:<role>`, labelled [`TOKEN_LABEL`]. The chart binds the baseline to all
//! tokens at once, by the group of their namespace. A token is never an admin.
//!
//! A holder who is a Developer in at least one project also gets a `RoleBinding` named
//! `zeabur-registry-<binding>` in the build registry's namespace to [`REGISTRY_ROLE`].

use std::collections::BTreeMap;

use k8s_openapi::api::rbac::v1::{RoleRef, Subject};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::{Deserialize, Serialize};
use zeabur_model::kernel::dns::is_dns_label;
use zeabur_model::kernel::names::{API_TOKENS_NAMESPACE, admin_only_namespace};

/// A `RoleBinding` that Members makes or shows.
#[expect(
    clippy::disallowed_types,
    reason = "Members makes and shows bindings; it decides no right from them"
)]
pub type RoleBinding = k8s_openapi::api::rbac::v1::RoleBinding;

/// A `ClusterRoleBinding` that Members makes or shows.
#[expect(
    clippy::disallowed_types,
    reason = "Members makes and shows bindings; it decides no right from them"
)]
pub type ClusterRoleBinding = k8s_openapi::api::rbac::v1::ClusterRoleBinding;

/// The prefix of a member's Kubernetes user name (`zeabur:<username>`), as Zeabur Identity names
/// its users.
pub const USER_PREFIX: &str = "zeabur:";

/// Label naming the member a binding is for.
pub const MEMBER_LABEL: &str = "zeabur.com/member";
/// Label naming the API token a binding is for.
pub const TOKEN_LABEL: &str = crate::api_token::LABEL;
/// The `ClusterRole` every member gets.
pub const BASELINE_ROLE: &str = "zeabur-member";
/// The `ClusterRole` that lets a Developer forward a port to the build registry, bound in its
/// namespace only.
pub const REGISTRY_ROLE: &str = "zeabur-registry-client";
/// The API group of the RBAC objects.
pub const RBAC_GROUP: &str = "rbac.authorization.k8s.io";
const MANAGED_BY: &str = "app.kubernetes.io/managed-by";
const ZEABUR: &str = "zeabur";

/// What a member may do in one project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
#[derive(strum::Display, strum::VariantArray)]
#[strum(serialize_all = "camelCase")]
pub enum ProjectRole {
    /// Deploys, changes variables, restarts, reads logs and Secrets, opens terminals, backs up
    /// and restores volumes with K8up.
    Developer,
    /// Reads status and events.
    Viewer,
}

impl ProjectRole {
    /// The roles a member can be given, in the order to offer them.
    pub const ALL: &'static [Self] = <Self as strum::VariantArray>::VARIANTS;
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

    /// The role a binding to `role` gives, `None` when Zeabur does not offer it.
    #[must_use]
    pub fn of(role: &RoleRef) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|offered| role.kind == "ClusterRole" && offered.cluster_role() == role.name)
    }
}

/// A member's role in a project.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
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

    /// Whom Zeabur made the object of `metadata` for, from its labels.
    #[must_use]
    pub fn of(metadata: &ObjectMeta) -> Option<Self> {
        let labels = metadata.labels.as_ref()?;
        if labels.get(MANAGED_BY).is_none_or(|by| by != ZEABUR) {
            return None;
        }
        labels
            .get(MEMBER_LABEL)
            .map(|username| Self::member(username))
            .or_else(|| labels.get(TOKEN_LABEL).map(|name| Self::token(name)))
    }

    /// The name of the holder's `ClusterRoleBinding`, and the start of their other bindings'.
    #[must_use]
    pub fn binding_name(&self) -> String {
        match self {
            Self::Member(username) => format!("zeabur-member-{username}"),
            Self::Token(name) => format!("zeabur-api-token-{name}"),
        }
    }

    /// The name of the holder's binding to `role` in a project.
    #[must_use]
    pub fn project_binding_name(&self, role: ProjectRole) -> String {
        format!("{}:{role}", self.binding_name())
    }

    /// The name of the holder's binding in the build registry's namespace, which is not a
    /// project binding.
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
                (MANAGED_BY.to_owned(), ZEABUR.to_owned()),
                (label.to_owned(), value.clone()),
            ])),
            ..ObjectMeta::default()
        }
    }

    /// Whether a binding in `namespace` with `subjects` gives its role to the holder. A
    /// `ClusterRoleBinding` has no namespace.
    #[must_use]
    pub fn named_in(&self, subjects: Option<&[Subject]>, namespace: Option<&str>) -> bool {
        subjects
            .into_iter()
            .flatten()
            .any(|s| self.is(s, namespace))
    }

    /// Whether `subject` is the holder. A token's ServiceAccount is also the user
    /// `system:serviceaccount:<namespace>:<name>` [k8s-authn]. A ServiceAccount without a
    /// namespace is in the `namespace` of the binding [k8s-rbac].
    ///
    /// [k8s-authn]: https://kubernetes.io/docs/reference/access-authn-authz/authentication/#service-account-tokens
    /// [k8s-rbac]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/pkg/registry/rbac/validation/rule.go
    #[must_use]
    pub fn is(&self, subject: &Subject, namespace: Option<&str>) -> bool {
        match (self, subject.kind.as_str()) {
            (Self::Member(username), "User") => {
                subject.name.strip_prefix(USER_PREFIX) == Some(username.as_str())
            }
            (Self::Token(name), "User") => {
                subject.name == format!("system:serviceaccount:{API_TOKENS_NAMESPACE}:{name}")
            }
            (Self::Token(name), "ServiceAccount") => {
                subject.namespace.as_deref().or(namespace) == Some(API_TOKENS_NAMESPACE)
                    && subject.name == *name
            }
            _ => false,
        }
    }

    /// The subject a binding names: the user, or the token's ServiceAccount.
    #[must_use]
    pub fn subjects(&self) -> Vec<Subject> {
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
        metadata: holder.metadata(holder.project_binding_name(role), Some(project)),
        role_ref: role_ref(role.cluster_role()),
        subjects: Some(holder.subjects()),
    }
}

/// The `ClusterRoleBinding` that gives a member the baseline.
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
#[must_use]
pub fn reaches_registry(wanted: &[ProjectGrant]) -> bool {
    wanted
        .iter()
        .any(|grant| grant.role == ProjectRole::Developer)
}

/// A project binding Zeabur made, as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    /// Whom it is for.
    pub holder: Holder,
    /// Its name.
    pub name: String,
    /// The project (its namespace).
    pub project: String,
    /// `None`: it names another role or not the holder (edited by hand), so it is replaced like a
    /// changed one.
    pub role: Option<ProjectRole>,
    /// Its `uid`, for a deletion that holds only while it is the same object.
    pub uid: Option<String>,
}

/// The project bindings among `objects` that Zeabur made, whatever their names.
#[must_use]
pub fn bindings_of(objects: Vec<RoleBinding>) -> Vec<Binding> {
    let mut bindings: Vec<Binding> = objects
        .into_iter()
        .filter_map(|object| {
            let holder = Holder::of(&object.metadata)?;
            let name = object.metadata.name?;
            if name == holder.registry_binding_name() {
                return None;
            }
            let project = object.metadata.namespace?;
            let role = ProjectRole::of(&object.role_ref)
                .filter(|_| holder.named_in(object.subjects.as_deref(), Some(&project)));
            Some(Binding {
                project,
                role,
                uid: object.metadata.uid,
                holder,
                name,
            })
        })
        .collect();
    bindings
        .sort_by(|a, b| (&a.holder, &a.project, &a.name).cmp(&(&b.holder, &b.project, &b.name)));
    bindings
}

/// Each member's projects, from `bindings`; a binding to another role is left out.
#[must_use]
pub fn grants_by_member<'a>(
    bindings: impl IntoIterator<Item = &'a Binding>,
) -> BTreeMap<String, Vec<ProjectGrant>> {
    let mut members: BTreeMap<&str, BTreeMap<&str, ProjectRole>> = BTreeMap::new();
    for binding in bindings {
        if let (Holder::Member(username), Some(role)) = (&binding.holder, binding.role) {
            record_role(members.entry(username).or_default(), &binding.project, role);
        }
    }
    members
        .into_iter()
        .map(|(name, roles)| (name.to_owned(), project_grants(roles)))
        .collect()
}

/// `holder`'s projects, from `bindings`; a binding to another role is left out. A project with
/// two bindings, as while a role changes, gives the larger role.
#[must_use]
pub fn grants_of(bindings: &[Binding], holder: &Holder) -> Vec<ProjectGrant> {
    let mut roles: BTreeMap<&str, ProjectRole> = BTreeMap::new();
    for binding in bindings.iter().filter(|b| b.holder == *holder) {
        if let Some(role) = binding.role {
            record_role(&mut roles, &binding.project, role);
        }
    }
    project_grants(roles)
}

fn record_role<'a>(
    roles: &mut BTreeMap<&'a str, ProjectRole>,
    project: &'a str,
    role: ProjectRole,
) {
    let held = roles.entry(project).or_insert(role);
    if role == ProjectRole::Developer {
        *held = role;
    }
}

fn project_grants(roles: BTreeMap<&str, ProjectRole>) -> Vec<ProjectGrant> {
    roles
        .into_iter()
        .map(|(project, role)| ProjectGrant {
            project: project.to_owned(),
            role,
        })
        .collect()
}

/// One write towards a member's wanted projects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Delete a binding that is not wanted.
    Delete(Binding),
    /// Create a binding that is wanted.
    Create(ProjectGrant),
}

/// The writes that take `holder`'s `current` bindings to `wanted`. Creates come first, so a
/// refused one leaves the member what they had. Only a binding that has the name of a new one goes
/// before it.
#[must_use]
pub fn steps(holder: &Holder, current: &[Binding], wanted: &[ProjectGrant]) -> Vec<Step> {
    let mine: Vec<&Binding> = current.iter().filter(|b| b.holder == *holder).collect();
    let gives = |binding: &Binding, grant: &ProjectGrant| {
        binding.project == grant.project && binding.role == Some(grant.role)
    };
    let missing: Vec<&ProjectGrant> = wanted
        .iter()
        .filter(|grant| !mine.iter().any(|binding| gives(binding, grant)))
        .collect();
    let (first, last): (Vec<&Binding>, Vec<&Binding>) = mine
        .into_iter()
        .filter(|binding| !wanted.iter().any(|grant| gives(binding, grant)))
        .partition(|binding| {
            missing.iter().any(|grant| {
                binding.project == grant.project
                    && binding.name == holder.project_binding_name(grant.role)
            })
        });
    let delete = |binding: &Binding| Step::Delete(binding.clone());
    first
        .into_iter()
        .map(delete)
        .chain(missing.into_iter().map(|grant| Step::Create(grant.clone())))
        .chain(last.into_iter().map(delete))
        .collect()
}

/// The wanted projects, checked: each a namespace name, each once.
///
/// # Errors
///
/// The sentence that says which project is not a name, is admin-only or is named twice.
pub fn check(projects: &[ProjectGrant]) -> Result<Vec<ProjectGrant>, String> {
    let mut seen = BTreeMap::new();
    for grant in projects {
        if !is_dns_label(&grant.project) {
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

/// Why a change is refused before any object is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The request is malformed.
    Bad(String),
    /// Zeabur refuses the change itself: `key` is the sentence and `key.fix` the fix.
    Refused {
        /// What is refused.
        detail: &'static str,
        /// What to do instead.
        fix: &'static str,
        /// The interface's message key.
        key: &'static str,
    },
}

/// The roles asked for, checked against the request and what the chart installed.
///
/// # Errors
///
/// A [`Refusal`] when a project is named twice or is not a project, an admin is given projects,
/// or roles are asked for while the chart installed no member roles (`offered`).
pub fn wanted_projects(
    admin: bool,
    projects: &[ProjectGrant],
    offered: bool,
) -> Result<Vec<ProjectGrant>, Refusal> {
    let projects = check(projects).map_err(Refusal::Bad)?;
    if admin && !projects.is_empty() {
        return Err(Refusal::Bad(
            "An admin's rights cover every project: leave the projects out.".to_owned(),
        ));
    }
    if !offered && !projects.is_empty() {
        return Err(Refusal::Refused {
            detail: "Zeabur was installed without the member roles, so it cannot give roles in projects.",
            fix: "Install the chart with memberRoles.enabled=true, or make the member an admin.",
            key: "members.noProjectRoles",
        });
    }
    Ok(projects)
}

/// Refuses a change that removes `person` or takes away their admin rights.
///
/// # Errors
///
/// A [`Refusal::Refused`] when `person` (as Kubernetes sees them) is the member.
pub fn own_change(person: &str, change: &MemberChange) -> Result<(), Refusal> {
    let own = |username: &str| person == format!("{USER_PREFIX}{}", username.trim());
    match change {
        MemberChange::Remove { username } if own(username) => Err(Refusal::Refused {
            detail: "You cannot remove yourself.",
            fix: "Ask another admin to remove you.",
            key: "members.removeSelf",
        }),
        MemberChange::Access {
            username,
            admin: false,
            ..
        } if own(username) => Err(Refusal::Refused {
            detail: "You cannot take away your own admin rights.",
            fix: "Ask another admin to change your access.",
            key: "members.demoteSelf",
        }),
        MemberChange::Invite { .. }
        | MemberChange::Access { .. }
        | MemberChange::Project { .. }
        | MemberChange::Remove { .. }
        | MemberChange::CreateToken { .. }
        | MemberChange::TokenAccess { .. }
        | MemberChange::RenewToken { .. }
        | MemberChange::DeleteToken { .. }
        | MemberChange::ConnectApp { .. }
        | MemberChange::EditApp { .. }
        | MemberChange::ReplaceAppSecret { .. }
        | MemberChange::DisconnectApp { .. } => Ok(()),
    }
}

/// Where an app that members sign in to runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum AppKind {
    /// On a server, which can keep a secret.
    Server,
    /// In a browser or on a person's device, which cannot.
    Device,
}

/// A change to the members, as a person asks for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum MemberChange {
    /// Invite someone: a one-time link that adds a passkey to their account, the member made
    /// first when new. An existing member keeps their name and access.
    #[serde(rename_all = "camelCase")]
    Invite {
        /// Login name: lower-case letters, digits, `-` and `.`, at most 63 characters.
        #[cfg_attr(
            feature = "openapi",
            schema(
                max_length = 63,
                pattern = r"^[a-z0-9]([-a-z0-9]*[a-z0-9])?(\.[a-z0-9]([-a-z0-9]*[a-z0-9])?)*$"
            )
        )]
        username: String,
        /// Name shown in the interface, for a new member.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display_name: Option<String>,
        /// Whether a new member is an admin account.
        #[serde(default)]
        admin: bool,
        /// A new member's roles in projects, when they are not an admin.
        #[serde(default)]
        projects: Vec<ProjectGrant>,
    },
    /// Change what a member may do: an admin account, or roles in chosen projects (a project left
    /// out loses theirs). Nobody makes their own account a regular one.
    #[serde(rename_all = "camelCase")]
    Access {
        /// The member.
        username: String,
        /// An admin account, with full rights in every project.
        admin: bool,
        /// Roles in projects; empty for an admin.
        #[serde(default)]
        projects: Vec<ProjectGrant>,
    },
    /// Change a member's role in one project. Their other projects stay as they are.
    #[serde(rename_all = "camelCase")]
    Project {
        /// The member, not an admin.
        username: String,
        /// The project (its namespace).
        project: String,
        /// The role there; left out, the member loses the project.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<ProjectRole>,
    },
    /// Remove a member: the role bindings Zeabur made for them, then the member, whose links,
    /// passkeys, linked accounts and sessions end with them. Nobody removes themselves.
    #[serde(rename_all = "camelCase")]
    Remove {
        /// The member.
        username: String,
    },
    /// Make an API token: its ServiceAccount, the access a member would get, and its first token.
    #[serde(rename_all = "camelCase")]
    CreateToken {
        /// Its name: lower-case letters, digits and `-`, at most 63 characters.
        #[cfg_attr(
            feature = "openapi",
            schema(max_length = 63, pattern = "^[a-z0-9]([-a-z0-9]*[a-z0-9])?$")
        )]
        name: String,
        /// Its roles in projects.
        #[serde(default)]
        projects: Vec<ProjectGrant>,
        /// How long the token should last; kube-apiserver may cut it.
        expiration_seconds: i64,
    },
    /// Change what an API token may do, as for a member.
    #[serde(rename_all = "camelCase")]
    TokenAccess {
        /// The token.
        name: String,
        /// Its roles in projects.
        #[serde(default)]
        projects: Vec<ProjectGrant>,
    },
    /// Issue another token; earlier ones work until they expire.
    #[serde(rename_all = "camelCase")]
    RenewToken {
        /// The token.
        name: String,
        /// How long the new token should last.
        expiration_seconds: i64,
    },
    /// Delete an API token: its bindings, then its ServiceAccount, which revokes its tokens.
    #[serde(rename_all = "camelCase")]
    DeleteToken {
        /// The token.
        name: String,
    },
    /// Connect an app, so that members can sign in to it: its `OAuthClient`, with a client ID
    /// made from its name, and a secret when it runs on a server.
    #[serde(rename_all = "camelCase")]
    ConnectApp {
        /// Its name, which members see when they sign in.
        #[cfg_attr(feature = "openapi", schema(max_length = 128))]
        name: String,
        /// Where it runs. This cannot change later.
        kind: AppKind,
        /// The addresses a sign-in may return to (redirect URIs), compared exactly.
        #[cfg_attr(feature = "openapi", schema(max_items = 16))]
        addresses: Vec<String>,
        /// Where people open it. Anyone who opens the sign-in page can see it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        home_url: Option<String>,
        /// Whether it can act on the cluster as each person who signs in.
        #[serde(default)]
        cluster_access: bool,
    },
    /// Change an app: all of these replace what it has.
    #[serde(rename_all = "camelCase")]
    EditApp {
        /// The app.
        client_id: String,
        /// Its name.
        #[cfg_attr(feature = "openapi", schema(max_length = 128))]
        name: String,
        /// The addresses a sign-in may return to; none for an app that uses no address.
        #[cfg_attr(feature = "openapi", schema(max_items = 16))]
        addresses: Vec<String>,
        /// Where people open it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        home_url: Option<String>,
        /// Whether it can act on the cluster as each person who signs in.
        cluster_access: bool,
    },
    /// Give an app on a server another secret. The one it has stops working at once.
    #[serde(rename_all = "camelCase")]
    ReplaceAppSecret {
        /// The app.
        client_id: String,
    },
    /// Disconnect an app: members can no longer sign in to it with Zeabur.
    #[serde(rename_all = "camelCase")]
    DisconnectApp {
        /// The app.
        client_id: String,
    },
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_test_support::names::assert_serde_names;

    use super::*;

    #[test]
    fn derived_names_are_the_ones_serde_writes() {
        assert_serde_names(|role: ProjectRole| role.to_string());
    }

    fn binding(username: &str, project: &str, role: Option<ProjectRole>) -> Binding {
        Binding {
            holder: Holder::member(username),
            name: format!("zeabur-member-{username}"),
            project: project.to_owned(),
            role,
            uid: Some(format!("uid-{project}")),
        }
    }

    fn value(object: impl Serialize) -> serde_json::Value {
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
        assert_eq!(object["metadata"]["name"], "zeabur-member-ada:viewer");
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
        assert_eq!(object["metadata"]["name"], "zeabur-api-token-ci:developer");
        assert_eq!(object["metadata"]["labels"][TOKEN_LABEL], "ci");
        assert_eq!(object["metadata"]["labels"].get(MEMBER_LABEL), None);
        assert_eq!(
            object["subjects"],
            json!([{"kind": "ServiceAccount", "name": "ci", "namespace": API_TOKENS_NAMESPACE}])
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
    fn a_binding_zeabur_labelled_is_read_whatever_its_name_and_the_larger_of_two_roles_counts() {
        let object = |name: &str, by: &str, label: &str, role: &str| -> RoleBinding {
            serde_json::from_value(json!({
                "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "RoleBinding",
                "metadata": {"name": name, "namespace": "shop",
                             "labels": {MANAGED_BY: by, MEMBER_LABEL: label}},
                "roleRef": {"apiGroup": RBAC_GROUP, "kind": "ClusterRole", "name": role},
                "subjects": Holder::member(label).subjects(),
            }))
            .unwrap()
        };
        let read = bindings_of(vec![
            object(
                "zeabur-member-ada",
                "zeabur",
                "ada",
                "zeabur-project-developer",
            ),
            object(
                "zeabur-member-ada:viewer",
                "zeabur",
                "ada",
                "zeabur-project-viewer",
            ),
            object("someone-elses", "helm", "cy", "zeabur-project-developer"),
            object("zeabur-member-bob", "zeabur", "bob", "admin"),
            object(
                "zeabur-registry-zeabur-member-bob",
                "zeabur",
                "bob",
                REGISTRY_ROLE,
            ),
        ]);
        assert_eq!(
            read.iter()
                .map(|b| (b.holder.clone(), b.name.as_str(), b.role))
                .collect::<Vec<_>>(),
            [
                (
                    Holder::member("ada"),
                    "zeabur-member-ada",
                    Some(ProjectRole::Developer)
                ),
                (
                    Holder::member("ada"),
                    "zeabur-member-ada:viewer",
                    Some(ProjectRole::Viewer)
                ),
                (Holder::member("bob"), "zeabur-member-bob", None)
            ]
        );
        assert_eq!(
            grants_by_member(&read),
            BTreeMap::from([(
                "ada".to_owned(),
                vec![grant("shop", ProjectRole::Developer)]
            )])
        );
    }

    /// A `RoleBinding` gives its role to its subjects alone, whatever its labels say.
    #[test]
    fn a_binding_that_does_not_name_its_holder_gives_them_no_role_and_is_replaced() {
        let ada = Holder::member("ada");
        let developer = [grant("shop", ProjectRole::Developer)];
        for subjects in [
            None,
            Some(Vec::new()),
            Some(Holder::member("cy").subjects()),
        ] {
            let mut object = role_binding("shop", &ada, ProjectRole::Developer);
            object.subjects = subjects;
            let read = bindings_of(vec![object]);
            assert_eq!(grants_of(&read, &ada), []);
            assert_eq!(
                steps(&ada, &read, &developer),
                [
                    Step::Delete(read[0].clone()),
                    Step::Create(developer[0].clone())
                ]
            );
        }
    }

    #[test]
    fn a_binding_that_names_a_tokens_user_gives_the_token_its_role() {
        let ci = Holder::token("ci");
        let wanted = [grant("shop", ProjectRole::Developer)];
        let mut object = role_binding("shop", &ci, ProjectRole::Developer);
        object.subjects = Some(vec![Subject {
            api_group: Some(RBAC_GROUP.to_owned()),
            kind: "User".to_owned(),
            name: "system:serviceaccount:zeabur-api-tokens:ci".to_owned(),
            namespace: None,
        }]);
        let read = bindings_of(vec![object]);
        assert_eq!(grants_of(&read, &ci), wanted);
        assert_eq!(steps(&ci, &read, &wanted), []);
    }

    /// As `appliesToUser` in Kubernetes' RBAC authorizer.
    #[test]
    fn a_service_account_without_a_namespace_is_in_that_of_the_binding() {
        let ci = Holder::token("ci");
        let mut subject = ci.subjects().remove(0);
        subject.namespace = None;
        assert!(ci.is(&subject, Some(API_TOKENS_NAMESPACE)));
        assert!(!ci.is(&subject, Some("shop")));
        assert!(!ci.is(&subject, None));
    }

    #[test]
    fn member_grants_from_one_pass_keep_the_strongest_role_per_project() {
        use ProjectRole::{Developer, Viewer};
        let first = [
            binding("ada", "shop", Some(Viewer)),
            binding("bob", "shop", Some(Viewer)),
            binding("cy", "shop", None),
        ];
        let second = [
            binding("ada", "api", Some(Viewer)),
            binding("ada", "shop", Some(Developer)),
            Binding {
                holder: Holder::token("ada"),
                ..binding("ada", "api", Some(Developer))
            },
        ];
        assert_eq!(
            grants_by_member(first.iter().chain(&second)),
            BTreeMap::from([
                (
                    "ada".to_owned(),
                    vec![grant("api", Viewer), grant("shop", Developer)]
                ),
                ("bob".to_owned(), vec![grant("shop", Viewer)]),
            ])
        );
    }

    #[test]
    fn a_changed_role_is_created_before_the_old_one_is_deleted() {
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
                Step::Create(grant("new", ProjectRole::Viewer)),
                Step::Create(grant("shop", ProjectRole::Developer)),
                Step::Delete(binding("ada", "shop", Some(ProjectRole::Viewer))),
                Step::Delete(binding("ada", "old", Some(ProjectRole::Viewer))),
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
        assert!(check(&[grant(API_TOKENS_NAMESPACE, ProjectRole::Viewer)]).is_err());
        let refused = check(&[grant("zeabur-s3-destinations", ProjectRole::Viewer)]).unwrap_err();
        assert!(refused.contains("the keys of S3 destinations"), "{refused}");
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

    #[test]
    fn changes_read_as_the_interface_sends_them() {
        let change: MemberChange = serde_json::from_value(json!({
            "op": "access", "username": "bob", "admin": false,
            "projects": [{"project": "shop", "role": "viewer"}]
        }))
        .unwrap();
        assert_eq!(
            change,
            MemberChange::Access {
                username: "bob".to_owned(),
                admin: false,
                projects: vec![grant("shop", ProjectRole::Viewer)],
            }
        );
    }

    #[test]
    fn nobody_removes_themselves_or_drops_their_own_admin_rights() {
        let remove = MemberChange::Remove {
            username: " ada ".to_owned(),
        };
        assert!(own_change("zeabur:ada", &remove).is_err());
        assert!(own_change("zeabur:bob", &remove).is_ok());
        let demote = MemberChange::Access {
            username: "ada".to_owned(),
            admin: false,
            projects: Vec::new(),
        };
        assert!(own_change("zeabur:ada", &demote).is_err());
    }

    #[test]
    fn roles_in_projects_need_the_chart_roles_and_no_admin() {
        let one = [grant("shop", ProjectRole::Viewer)];
        assert!(wanted_projects(true, &one, true).is_err());
        assert!(matches!(
            wanted_projects(false, &one, false),
            Err(Refusal::Refused { .. })
        ));
        assert_eq!(wanted_projects(false, &one, true).unwrap().len(), 1);
    }
}
