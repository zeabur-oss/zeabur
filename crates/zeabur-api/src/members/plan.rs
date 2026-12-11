//! Members' changes as plans: inviting someone, changing what a member may do and removing one are
//! planned first, then applied as the writes the plan returned (see [`crate::writes`]).
//!
//! Each write carries the precondition of the object it read: a deletion its `uid`, a patch a
//! `test` of its `uid` and `resourceVersion`, so an object changed since the plan is refused. An
//! invitation's token is made at planning: its hash is in the `Invitation` write and its link in
//! the plan, which works once the writes are applied.
//!
//! API tokens ([`super::tokens`]) are planned the same way.

use std::collections::BTreeSet;

use axum::extract::State;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_identity_api::user::User;
use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, ServiceAccount};
use zeabur_kube::k8s_openapi::api::rbac::v1::{ClusterRoleBinding, RoleBinding, RoleRef, Subject};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ResourceRef, WriteBody, WriteRequest};
use zeabur_plan::{FILLED_AT_APPLY, Write, api_token};

use super::USER_PREFIX;
use super::access::{self, Binding, Holder, ProjectGrant, ProjectRole, RBAC_GROUP, Step};
use super::directory::{IdentityKind, Named, setup_links};
use super::handlers::{directory, issuer_of};
use super::tokens::{self, IssuedTokenView};
use super::writes::{
    INVITE_SECONDS, SetupLinkView, admin_patch, bad, is_username, link, made_invitation, new_user,
    refuse, user_object,
};
use crate::error::{ApiError, Problems, read_problem, to_json};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::settings::{IdentitySettings, ServiceAddress};
use crate::writes::{ClusterWrite, WriteTarget, yaml};

/// The API group of a `TokenRequest`, the `serviceaccounts/token` subresource.
const TOKEN_REQUEST_GROUP: &str = "authentication.k8s.io";

/// A change to the members, as a person asks for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum MemberChange {
    /// Invite someone: a one-time link that adds a passkey to their account, the member made
    /// first when new. An existing member keeps their name and access.
    #[serde(rename_all = "camelCase")]
    Invite {
        /// Login name: lower-case letters, digits, `-` and `.`, at most 63 characters.
        #[schema(
            max_length = 63,
            pattern = r"^[a-z0-9]([-a-z0-9]*[a-z0-9])?(\.[a-z0-9]([-a-z0-9]*[a-z0-9])?)*$"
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
    /// Remove a member: the role bindings Zeabur made for them, their links, passkeys, linked
    /// accounts and sessions, then the member. Nobody removes themselves.
    #[serde(rename_all = "camelCase")]
    Remove {
        /// The member.
        username: String,
    },
    /// Make an API token: its ServiceAccount, the access a member would get, and its first token.
    #[serde(rename_all = "camelCase")]
    CreateToken {
        /// Its name: lower-case letters, digits and `-`, at most 63 characters.
        #[schema(max_length = 63, pattern = "^[a-z0-9]([-a-z0-9]*[a-z0-9])?$")]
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
}

/// A member plan: the writes, and for an invitation its link.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemberPlan {
    /// The writes, in order; send them back to `apply` unchanged.
    pub writes: Vec<ClusterWrite>,
    /// For an invitation: the link. Only its hash is in the writes, and it works once they are
    /// applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<SetupLinkView>,
    /// For an invitation: whether it makes a new member.
    pub new_member: bool,
}

/// A member plan to apply: the change and the writes its plan returned.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct MemberApply {
    /// The change that was planned.
    pub change: MemberChange,
    /// The writes `plan` returned.
    pub writes: Vec<ClusterWrite>,
}

/// What an applied member plan made.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemberApplied {
    /// For a new or renewed API token: the token, shown once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issued: Option<IssuedTokenView>,
}

/// The writes a change needs.
#[derive(Debug, Clone, Default)]
struct Computed {
    writes: Vec<ClusterWrite>,
    link: Option<SetupLinkView>,
    new_member: bool,
}

/// The roles asked for, checked against the request and what the chart installed.
pub(crate) fn wanted_projects(
    admin: bool,
    projects: &[ProjectGrant],
    offered: bool,
) -> Result<Vec<ProjectGrant>, ApiError> {
    let projects = access::check(projects).map_err(bad)?;
    if admin && !projects.is_empty() {
        return Err(bad(
            "An admin's rights cover every project: leave the projects out.",
        ));
    }
    if !offered && !projects.is_empty() {
        return Err(refuse(
            "Zeabur was installed without the member roles, so it cannot give roles in projects.",
            "Install the chart with memberRoles.enabled=true, or make the member an admin.",
            "members.noProjectRoles",
        ));
    }
    Ok(projects)
}

fn no_member(username: &str) -> ApiError {
    ApiError::from(Problem::new(
        Kind::NotFound,
        format!("There is no member {username}."),
    ))
}

impl Computed {
    #[expect(
        clippy::disallowed_types,
        reason = "a plan write carries the raw object of any kind"
    )]
    fn create(&mut self, target: WriteTarget, body: Value) {
        let after_yaml = yaml(&body);
        self.writes.push(ClusterWrite {
            after_yaml,
            ..ClusterWrite::new(target, Write::Create { body }, None, None)
        });
    }

    /// A deletion that holds only while the object has `uid`; `before` is shown, `None` for
    /// objects whose contents are not shown (credentials).
    #[expect(
        clippy::disallowed_types,
        reason = "a plan write carries the raw object of any kind"
    )]
    fn delete(&mut self, target: WriteTarget, uid: Option<String>, before: Option<Value>) {
        self.writes.push(ClusterWrite {
            before_yaml: before.and_then(|before| yaml(&before)),
            ..ClusterWrite::delete(target, uid, None)
        });
    }

    /// The baseline binding, created when it is not there yet.
    fn baseline(&mut self, holder: &Holder, held: Option<&ClusterRoleBinding>) {
        if held.is_none() {
            self.create(
                WriteTarget::of(
                    &ResourceRef::of::<ClusterRoleBinding>(),
                    "",
                    &holder.binding_name(),
                ),
                plain(access::baseline_binding(holder)),
            );
        }
    }

    /// The project bindings that take `current` to `wanted`, and the binding in the build
    /// registry's namespace while `wanted` holds a Developer role, deletions first.
    fn bindings(
        &mut self,
        holder: &Holder,
        current: &[Binding],
        wanted: &[ProjectGrant],
        registry: Option<&Registry>,
    ) {
        let name = holder.binding_name();
        let (deletes, creates): (Vec<Step>, Vec<Step>) = access::steps(holder, current, wanted)
            .into_iter()
            .partition(|step| matches!(step, Step::Delete(_)));
        let registry = registry.map(|registry| {
            let target = WriteTarget::of(
                &ResourceRef::of::<RoleBinding>(),
                &registry.namespace,
                &holder.registry_binding_name(),
            );
            (registry, target)
        });
        if let Some((registry, target)) = &registry
            && let Some(held) = &registry.held
            && !access::reaches_registry(wanted)
        {
            self.delete(target.clone(), held.metadata.uid.clone(), Some(plain(held)));
        }
        for step in deletes.into_iter().chain(creates) {
            match step {
                Step::Delete(binding) => {
                    let before = binding
                        .role
                        .map(|role| plain(access::role_binding(&binding.project, holder, role)));
                    self.delete(
                        WriteTarget::of(&ResourceRef::of::<RoleBinding>(), &binding.project, &name),
                        binding.uid,
                        before,
                    );
                }
                Step::Create(grant) => self.create(
                    WriteTarget::of(&ResourceRef::of::<RoleBinding>(), &grant.project, &name),
                    plain(access::role_binding(&grant.project, holder, grant.role)),
                ),
            }
        }
        if let Some((registry, target)) = registry
            && registry.held.is_none()
            && access::reaches_registry(wanted)
        {
            self.create(
                target,
                plain(access::registry_binding(&registry.namespace, holder)),
            );
        }
    }

    /// The patch that makes the member's `User` an admin or not, when it is not already.
    fn patch_admin(&mut self, namespace: &str, user: &User, admin: bool) {
        let Some(operations) = admin_patch(user, admin) else {
            return;
        };
        let target = identity_target(IdentityKind::User, namespace, user.name());
        let before = plain(user);
        let mut after = before.clone();
        if let Ok(patch) = json_patch::Patch::deserialize(&operations) {
            // A failed patch leaves `after` as it was.
            json_patch::patch(&mut after, &patch).unwrap_or_default();
        }
        let Value::Array(operations) = operations else {
            return;
        };
        self.writes.push(ClusterWrite::new(
            target,
            Write::Patch { operations },
            Some(&before),
            Some(&after),
        ));
    }
}

fn identity_target(kind: IdentityKind, namespace: &str, name: &str) -> WriteTarget {
    WriteTarget::of(&kind.resource(), namespace, name)
}

/// A typed object as a raw `Value`, as a write carries it.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn plain(object: impl Serialize) -> Value {
    serde_json::to_value(object).unwrap_or_default()
}

/// The holder's `ClusterRoleBinding`, if Zeabur made one.
async fn baseline_of(
    cluster: &dyn Cluster,
    holder: &Holder,
) -> Result<Option<ClusterRoleBinding>, ApiError> {
    let resource = ResourceRef::new(
        RBAC_GROUP,
        "v1",
        "clusterrolebindings",
        "ClusterRoleBinding",
    );
    get(cluster, &resource, None, &holder.binding_name()).await
}

/// The object `name` as a `K`, `None` when it is missing or is not a `K`.
async fn get<K: kube::Resource + DeserializeOwned>(
    cluster: &dyn Cluster,
    resource: &ResourceRef,
    namespace: Option<&str>,
    name: &str,
) -> Result<Option<K>, ApiError> {
    match cluster.get_object(resource, namespace, name).await {
        Ok(found) => Ok(found.and_then(|o| o.try_parse().ok())),
        Err(error) if error.code() == Some(404) => Ok(None),
        Err(error) => Err(read_problem(
            error,
            &format!("{} {name}", resource.kind),
            Denied::new(
                "get",
                &resource.group,
                &resource.resource,
                namespace,
                Some(name),
            ),
        )),
    }
}

/// The build registry's namespace, and the holder's binding there.
#[derive(Debug, Clone)]
struct Registry {
    namespace: String,
    held: Option<RoleBinding>,
}

/// The namespace of the build registry (`builds.registry`) when it is a Service whose namespace
/// exists. An external registry, or one not installed yet, gets no binding.
async fn registry_namespace(
    cluster: &dyn Cluster,
    registry: Option<&str>,
) -> Result<Option<String>, ApiError> {
    let Some(service) = registry.and_then(ServiceAddress::parse) else {
        return Ok(None);
    };
    let namespaces = ResourceRef::of::<Namespace>();
    let found = get::<Namespace>(cluster, &namespaces, None, &service.namespace).await?;
    Ok(found.map(|_| service.namespace))
}

/// `holder`'s binding in the build registry's `namespace`.
async fn registry_of(
    cluster: &dyn Cluster,
    holder: &Holder,
    namespace: Option<&str>,
) -> Result<Option<Registry>, ApiError> {
    let Some(namespace) = namespace else {
        return Ok(None);
    };
    let resource = ResourceRef::new(RBAC_GROUP, "v1", "rolebindings", "RoleBinding");
    let held = get(
        cluster,
        &resource,
        Some(namespace),
        &holder.registry_binding_name(),
    )
    .await?;
    Ok(Some(Registry {
        namespace: namespace.to_owned(),
        held,
    }))
}

/// Reads what `change` needs and works out its writes; writes nothing. `person` is who asks, as
/// Kubernetes sees them.
/// Refuses a change that removes `person` or takes away their admin rights.
fn own_change(person: &str, change: &MemberChange) -> Result<(), ApiError> {
    let own = |username: &str| person == format!("{USER_PREFIX}{}", username.trim());
    match change {
        MemberChange::Remove { username } if own(username) => Err(refuse(
            "You cannot remove yourself.",
            "Ask another admin to remove you.",
            "members.removeSelf",
        )),
        MemberChange::Access {
            username,
            admin: false,
            ..
        } if own(username) => Err(refuse(
            "You cannot take away your own admin rights.",
            "Ask another admin to change your access.",
            "members.demoteSelf",
        )),
        MemberChange::Invite { .. }
        | MemberChange::Access { .. }
        | MemberChange::Remove { .. }
        | MemberChange::CreateToken { .. }
        | MemberChange::TokenAccess { .. }
        | MemberChange::RenewToken { .. }
        | MemberChange::DeleteToken { .. } => Ok(()),
    }
}

async fn compute(
    state: &AppState,
    cluster: &dyn Cluster,
    person: &str,
    change: &MemberChange,
) -> Result<Computed, ApiError> {
    own_change(person, change)?;
    let identity = &state.settings.identity;
    let registry = registry_namespace(cluster, state.settings.builds.registry.as_deref()).await?;
    let registry = registry.as_deref();
    match change {
        MemberChange::Invite {
            username,
            display_name,
            admin,
            projects,
        } => {
            let projects = wanted_projects(*admin, projects, identity.project_roles)?;
            invite(
                state,
                cluster,
                registry,
                username.trim(),
                display_name.as_deref(),
                *admin,
                &projects,
            )
            .await
        }
        MemberChange::Access {
            username,
            admin,
            projects,
        } => {
            let projects = wanted_projects(*admin, projects, identity.project_roles)?;
            access_change(identity, cluster, registry, username, *admin, &projects).await
        }
        MemberChange::Remove { username } => remove(identity, cluster, registry, username).await,
        MemberChange::CreateToken {
            name,
            projects,
            expiration_seconds,
        } => {
            let projects = token_projects(identity, projects)?;
            create_token(
                cluster,
                registry,
                person,
                name,
                &projects,
                *expiration_seconds,
            )
            .await
        }
        MemberChange::TokenAccess { name, projects } => {
            let projects = token_projects(identity, projects)?;
            tokens::existing(cluster, name).await?;
            let mut computed = Computed::default();
            token_access(cluster, registry, &mut computed, name, &projects).await?;
            Ok(computed)
        }
        MemberChange::RenewToken {
            name,
            expiration_seconds,
        } => renew_token(cluster, name, *expiration_seconds).await,
        MemberChange::DeleteToken { name } => delete_token(cluster, registry, name).await,
    }
}

async fn create_token(
    cluster: &dyn Cluster,
    registry: Option<&str>,
    person: &str,
    name: &str,
    projects: &[ProjectGrant],
    seconds: i64,
) -> Result<Computed, ApiError> {
    api_token::check_name(name).map_err(tokens::refusal)?;
    api_token::check_seconds(seconds).map_err(tokens::refusal)?;
    if tokens::account(cluster, name).await?.is_some() {
        let mut problem = Problem::new(
            Kind::Conflict,
            format!("There is already an API token {name}."),
        );
        problem.summary = zeabur_core::message::Message::new("apiTokens.taken");
        return Err(ApiError::from(problem));
    }
    let account = api_token::service_account(name, person);
    let mut computed = Computed::default();
    computed.create(account_target(name), plain(&account));
    token_access(cluster, registry, &mut computed, name, projects).await?;
    computed.writes.push(token_request(name, seconds));
    Ok(computed)
}

async fn renew_token(
    cluster: &dyn Cluster,
    name: &str,
    seconds: i64,
) -> Result<Computed, ApiError> {
    api_token::check_seconds(seconds).map_err(tokens::refusal)?;
    let account = tokens::existing(cluster, name).await?;
    // A patch that only tests the ServiceAccount as read: the expiry recorded after the token is
    // issued moves its resourceVersion, so the same plan applied again issues no second token.
    let shown = plain(&account);
    let held = ClusterWrite::new(
        account_target(name),
        Write::Patch {
            operations: vec![
                json!({"op": "test", "path": "/metadata/uid", "value": account.metadata.uid}),
                json!({"op": "test", "path": "/metadata/resourceVersion",
                       "value": account.metadata.resource_version}),
            ],
        },
        Some(&shown),
        Some(&shown),
    );
    Ok(Computed {
        writes: vec![held, token_request(name, seconds)],
        ..Computed::default()
    })
}

/// The `TokenRequest` for the token `name`: apply sends it last and answers with the token.
fn token_request(name: &str, seconds: i64) -> ClusterWrite {
    let target = WriteTarget {
        api_version: format!("{TOKEN_REQUEST_GROUP}/v1"),
        kind: "TokenRequest".to_owned(),
        plural: "serviceaccounts/token".to_owned(),
        namespace: api_token::NAMESPACE.to_owned(),
        name: name.to_owned(),
    };
    let mut request = api_token::token_request(seconds);
    request.metadata.name = Some(name.to_owned());
    request.metadata.namespace = Some(api_token::NAMESPACE.to_owned());
    let body = plain(request);
    ClusterWrite::create(target, body.clone(), &body)
}

async fn delete_token(
    cluster: &dyn Cluster,
    registry: Option<&str>,
    name: &str,
) -> Result<Computed, ApiError> {
    let account = tokens::existing(cluster, name).await?;
    let holder = Holder::token(name);
    let mut computed = Computed::default();
    let current = access::bindings_for(cluster, &holder).await?;
    let registry = registry_of(cluster, &holder, registry).await?;
    computed.bindings(&holder, &current, &[], registry.as_ref());
    if let Some(held) = baseline_of(cluster, &holder).await? {
        computed.delete(
            WriteTarget::of(
                &ResourceRef::of::<ClusterRoleBinding>(),
                "",
                &holder.binding_name(),
            ),
            held.metadata.uid.clone(),
            Some(plain(held)),
        );
    }
    computed.delete(
        account_target(name),
        account.metadata.uid.clone(),
        Some(plain(account)),
    );
    Ok(computed)
}

fn account_target(name: &str) -> WriteTarget {
    WriteTarget::of(
        &ResourceRef::of::<ServiceAccount>(),
        api_token::NAMESPACE,
        name,
    )
}

/// A token's roles in projects. A token has no other rights, so it needs the chart's member roles.
fn token_projects(
    identity: &IdentitySettings,
    projects: &[ProjectGrant],
) -> Result<Vec<ProjectGrant>, ApiError> {
    if !identity.project_roles {
        return Err(refuse(
            "Zeabur was installed without the member roles, so an API token could get no role.",
            "Install the chart with memberRoles.enabled=true.",
            "apiTokens.noProjectRoles",
        ));
    }
    wanted_projects(false, projects, true)
}

/// The token's bindings as wanted: the baseline and a role in each of `projects`.
async fn token_access(
    cluster: &dyn Cluster,
    registry: Option<&str>,
    computed: &mut Computed,
    name: &str,
    projects: &[ProjectGrant],
) -> Result<(), ApiError> {
    let holder = Holder::token(name);
    let current = access::bindings_for(cluster, &holder).await?;
    let held = baseline_of(cluster, &holder).await?;
    let registry = registry_of(cluster, &holder, registry).await?;
    computed.bindings(&holder, &current, projects, registry.as_ref());
    computed.baseline(&holder, held.as_ref());
    Ok(())
}

/// An invitation: the member made first when new, the `Invitation` with the hash of a token
/// made now, then the member's earlier invitations deleted, so an older link stops working only
/// once the new one exists. The invitation's owner is the member's `User`, whose `uid` apply fills
/// in.
async fn invite(
    state: &AppState,
    cluster: &dyn Cluster,
    registry: Option<&str>,
    username: &str,
    display_name: Option<&str>,
    admin: bool,
    projects: &[ProjectGrant],
) -> Result<Computed, ApiError> {
    if !is_username(username) {
        return Err(bad(format!(
            "{username:?} cannot be a user name: use lower-case letters, digits, - and ., at \
             most 63 characters."
        )));
    }
    let identity = &state.settings.identity;
    let issuer = issuer_of(&setup_links(cluster, identity).await)?;
    let namespace = identity.namespace.as_str();
    let mut computed = Computed::default();
    let mut earlier = Vec::new();
    let owner = if let Some(user) = user_object(cluster, namespace, username).await? {
        let directory = directory(cluster, namespace).await?;
        earlier = directory
            .invitations
            .iter()
            .filter(|i| i.spec.user == username)
            .map(|i| (i.name().to_owned(), i.metadata.uid.clone()))
            .collect();
        ObjectMeta {
            uid: Some(FILLED_AT_APPLY.to_owned()),
            ..user.metadata
        }
    } else {
        computed.new_member = true;
        let user = new_user(namespace, username, display_name, admin);
        computed.create(
            identity_target(IdentityKind::User, namespace, username),
            to_json(&user)?,
        );
        if identity.project_roles {
            let holder = Holder::member(username);
            let current = access::bindings_for(cluster, &holder).await?;
            let held = baseline_of(cluster, &holder).await?;
            let registry = registry_of(cluster, &holder, registry).await?;
            computed.baseline(&holder, held.as_ref());
            computed.bindings(&holder, &current, projects, registry.as_ref());
        }
        ObjectMeta {
            uid: Some(FILLED_AT_APPLY.to_owned()),
            ..user.metadata
        }
    };
    let made = made_invitation(namespace, &owner, (state.clock)(), INVITE_SECONDS)?;
    computed.create(
        identity_target(IdentityKind::Invitation, namespace, made.invitation.name()),
        to_json(&made.invitation)?,
    );
    for (name, uid) in earlier {
        computed.delete(
            identity_target(IdentityKind::Invitation, namespace, &name),
            uid,
            None,
        );
    }
    computed.link = Some(SetupLinkView::new(
        link(&issuer, &made.token),
        username.to_owned(),
        made.expires_at,
        made.invitation.name().to_owned(),
        computed.new_member,
        false,
    ));
    Ok(computed)
}

async fn access_change(
    identity: &IdentitySettings,
    cluster: &dyn Cluster,
    registry: Option<&str>,
    username: &str,
    admin: bool,
    projects: &[ProjectGrant],
) -> Result<Computed, ApiError> {
    let namespace = identity.namespace.as_str();
    let Some(user) = user_object(cluster, namespace, username).await? else {
        return Err(no_member(username));
    };
    let mut computed = Computed::default();
    // What is taken away goes first, so a failure half-way never leaves more than was asked.
    if !admin {
        computed.patch_admin(namespace, &user, false);
    }
    if identity.project_roles {
        let holder = Holder::member(username);
        let current = access::bindings_for(cluster, &holder).await?;
        let held = baseline_of(cluster, &holder).await?;
        let registry = registry_of(cluster, &holder, registry).await?;
        computed.baseline(&holder, held.as_ref());
        computed.bindings(&holder, &current, projects, registry.as_ref());
    }
    if admin {
        computed.patch_admin(namespace, &user, true);
    }
    Ok(computed)
}

async fn remove(
    identity: &IdentitySettings,
    cluster: &dyn Cluster,
    registry: Option<&str>,
    username: &str,
) -> Result<Computed, ApiError> {
    let namespace = identity.namespace.as_str();
    let directory = directory(cluster, namespace).await?;
    let Some(user) = directory.user(username) else {
        return Err(no_member(username));
    };
    let mut computed = Computed::default();
    let holder = Holder::member(username);
    let current = access::bindings_for(cluster, &holder).await?;
    let registry = registry_of(cluster, &holder, registry).await?;
    computed.bindings(&holder, &current, &[], registry.as_ref());
    if let Some(held) = baseline_of(cluster, &holder).await? {
        computed.delete(
            WriteTarget::of(
                &ResourceRef::of::<ClusterRoleBinding>(),
                "",
                &holder.binding_name(),
            ),
            held.metadata.uid.clone(),
            Some(plain(held)),
        );
    }
    let invitations = directory
        .invitations
        .iter()
        .filter(|i| i.spec.user == username)
        .map(|i| (IdentityKind::Invitation, &i.metadata));
    let credentials = directory
        .credentials
        .iter()
        .filter(|c| c.spec.user == username)
        .map(|c| (IdentityKind::Credential, &c.metadata));
    let grants = directory
        .grants
        .iter()
        .filter(|g| g.spec.user == username)
        .map(|g| (IdentityKind::Grant, &g.metadata));
    for (kind, metadata) in invitations.chain(credentials).chain(grants) {
        let name = metadata.name.as_deref().unwrap_or_default();
        computed.delete(
            identity_target(kind, namespace, name),
            metadata.uid.clone(),
            None,
        );
    }
    let before = user_object(cluster, namespace, username).await?.map(plain);
    computed.delete(
        identity_target(IdentityKind::User, namespace, user.name()),
        user.metadata.uid.clone(),
        before,
    );
    Ok(computed)
}

fn username_of(change: &MemberChange) -> &str {
    match change {
        MemberChange::Invite { username, .. }
        | MemberChange::Access { username, .. }
        | MemberChange::Remove { username } => username.trim(),
        MemberChange::CreateToken { name, .. }
        | MemberChange::TokenAccess { name, .. }
        | MemberChange::RenewToken { name, .. }
        | MemberChange::DeleteToken { name } => name,
    }
}

/// Whose bindings a change writes.
fn holder_of(change: &MemberChange) -> Holder {
    match change {
        MemberChange::Invite { .. } | MemberChange::Access { .. } | MemberChange::Remove { .. } => {
            Holder::member(username_of(change))
        }
        MemberChange::CreateToken { .. }
        | MemberChange::TokenAccess { .. }
        | MemberChange::RenewToken { .. }
        | MemberChange::DeleteToken { .. } => Holder::token(username_of(change)),
    }
}

/// Works out the objects a change to the members writes; writes nothing.
#[utoipa::path(post, path = "/api/v1/members/plan", tag = "members",
    operation_id = "planMemberChange", request_body = MemberChange,
    responses((status = 200, body = MemberPlan),
              Problems<400>,
              Problems<403>,
              Problems<404>,
              Problems<409>))]
pub(crate) async fn plan(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(change): Json<MemberChange>,
) -> Result<Json<MemberPlan>, ApiError> {
    let identity = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    let computed = compute(&state, cluster.as_ref(), &identity.username, &change).await?;
    Ok(Json(MemberPlan {
        writes: computed.writes,
        link: computed.link,
        new_member: computed.new_member,
    }))
}

/// Why `write` is not one a plan of `change` makes, with Zeabur Identity in `namespace`.
fn out_of_scope(
    namespace: &str,
    change: &MemberChange,
    write: &ClusterWrite,
) -> Option<&'static str> {
    if write.fill.is_some() {
        return Some("a member plan fills in no value");
    }
    let target = &write.target;
    let name = username_of(change);
    let holder = holder_of(change);
    let creates = matches!(write.write, Write::Create { .. });
    let deletes = matches!(write.write, Write::Delete { .. });
    let inviting = matches!(change, MemberChange::Invite { .. });
    let fits = if target.group() == super::GROUP {
        target.namespace == namespace
            && match target.plural.as_str() {
                "users" => {
                    target.name == name
                        && match change {
                            MemberChange::Invite { .. } => creates,
                            MemberChange::Access { .. } => {
                                matches!(write.write, Write::Patch { .. })
                            }
                            MemberChange::Remove { .. } => deletes,
                            MemberChange::CreateToken { .. }
                            | MemberChange::TokenAccess { .. }
                            | MemberChange::RenewToken { .. }
                            | MemberChange::DeleteToken { .. } => false,
                        }
                }
                "invitations" => {
                    (deletes && (inviting || matches!(change, MemberChange::Remove { .. })))
                        || (creates && inviting && invites(write, name))
                }
                "credentials" | "grants" => {
                    deletes && matches!(change, MemberChange::Remove { .. })
                }
                _ => false,
            }
    } else if target.is(RBAC_GROUP, "clusterrolebindings") {
        target.name == holder.binding_name()
            && (deletes || binds_alone(write, &holder, &[access::BASELINE_ROLE]))
    } else if target.is(RBAC_GROUP, "rolebindings") {
        let roles: &[&str] = if target.name == holder.binding_name() {
            &ProjectRole::ALL.map(ProjectRole::cluster_role)
        } else if target.name == holder.registry_binding_name() {
            &[access::REGISTRY_ROLE]
        } else {
            &[]
        };
        !roles.is_empty() && (deletes || binds_alone(write, &holder, roles))
    } else if is_token_request(write) {
        target.namespace == api_token::NAMESPACE
            && target.name == name
            && creates
            && matches!(
                change,
                MemberChange::CreateToken { .. } | MemberChange::RenewToken { .. }
            )
    } else {
        target.is("", "serviceaccounts")
            && target.namespace == api_token::NAMESPACE
            && target.name == name
            && match change {
                MemberChange::CreateToken { .. } => creates,
                MemberChange::RenewToken { .. } => matches!(write.write, Write::Patch { .. }),
                MemberChange::DeleteToken { .. } => deletes,
                MemberChange::Invite { .. }
                | MemberChange::Access { .. }
                | MemberChange::Remove { .. }
                | MemberChange::TokenAccess { .. } => false,
            }
    };
    (!fits).then_some("a member plan does not make that write")
}

/// Whether `write` creates a binding that gives `holder`, and no one else, one of `roles`.
#[expect(
    clippy::disallowed_methods,
    reason = "a plan write carries the raw object of any kind"
)]
fn binds_alone(write: &ClusterWrite, holder: &Holder, roles: &[&str]) -> bool {
    let Write::Create { body } = &write.write else {
        return false;
    };
    let subjects = body
        .get("subjects")
        .and_then(|subjects| serde_json::from_value::<Vec<Subject>>(subjects.clone()).ok());
    let role = body
        .get("roleRef")
        .and_then(|role| serde_json::from_value::<RoleRef>(role.clone()).ok());
    subjects == Some(holder.subjects())
        && role.is_some_and(|role| {
            role.api_group == RBAC_GROUP
                && role.kind == "ClusterRole"
                && roles.contains(&role.name.as_str())
        })
}

fn is_token_request(write: &ClusterWrite) -> bool {
    write
        .target
        .is(TOKEN_REQUEST_GROUP, "serviceaccounts/token")
}

/// Whether `write` makes an invitation for `username`, owned by their `User`, whose `uid` apply
/// fills in.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn invites(write: &ClusterWrite, username: &str) -> bool {
    let Write::Create { body } = &write.write else {
        return false;
    };
    let owners = body
        .pointer("/metadata/ownerReferences")
        .and_then(Value::as_array);
    body.pointer("/spec/user").and_then(Value::as_str) == Some(username)
        && owners.is_some_and(|owners| {
            matches!(owners.as_slice(), [owner]
                if owner.get("kind").and_then(Value::as_str) == Some("User")
                    && owner.get("name").and_then(Value::as_str) == Some(username)
                    && owner.get("uid").and_then(Value::as_str) == Some(FILLED_AT_APPLY))
        })
}

/// The `uid` of the owner `write` names first, as planned.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn owner_uid(write: &ClusterWrite) -> Option<&str> {
    let Write::Create { body } = &write.write else {
        return None;
    };
    body.pointer("/metadata/ownerReferences/0/uid")
        .and_then(Value::as_str)
}

/// `writes` without the deletions of objects already gone. A deletion of an invitation, passkey or
/// grant is refused when the object, read now as the person, belongs to another member than
/// `username`.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
async fn present(
    cluster: &dyn Cluster,
    username: &str,
    writes: Vec<ClusterWrite>,
) -> Result<Vec<ClusterWrite>, ApiError> {
    let mut kept = Vec::new();
    for (index, write) in writes.into_iter().enumerate() {
        if !matches!(write.write, Write::Delete { .. }) {
            kept.push(write);
            continue;
        }
        let target = &write.target;
        let (_, version) = target
            .api_version
            .rsplit_once('/')
            .unwrap_or(("", target.api_version.as_str()));
        let resource = ResourceRef::new(target.group(), version, &target.plural, &target.kind);
        let namespace = (!target.namespace.is_empty()).then_some(target.namespace.as_str());
        let found = match cluster.get_object(&resource, namespace, &target.name).await {
            Ok(found) => found,
            Err(error) if error.code() == Some(404) => None,
            Err(error) => {
                return Err(read_problem(
                    error,
                    &format!("{} {}", target.kind, target.name),
                    Denied::new(
                        "get",
                        target.group(),
                        &target.plural,
                        namespace,
                        Some(&target.name),
                    ),
                ));
            }
        };
        let Some(found) = found else {
            continue;
        };
        let member_owned = target.group() == super::GROUP
            && matches!(
                target.plural.as_str(),
                "invitations" | "credentials" | "grants"
            );
        if member_owned
            && found.data.pointer("/spec/user").and_then(Value::as_str) != Some(username)
        {
            return Err(ApiError::from(Problem::new(
                Kind::BadRequest,
                format!(
                    "Write {index} ({} {} {}) is not one this apply makes: it deletes another \
                     member's object.",
                    target.api_version, target.plural, target.name
                ),
            )));
        }
        kept.push(write);
    }
    Ok(kept)
}

/// Dry-runs `writes`, then writes them, as the person.
async fn send(cluster: &dyn Cluster, writes: &[ClusterWrite]) -> Result<(), ApiError> {
    let requests: Vec<WriteRequest> = writes
        .iter()
        .map(|w| crate::writes::request(&w.target.object(), &w.write))
        .collect();
    match crate::writes::send(cluster, &requests).await {
        Ok(_) => Ok(()),
        Err(refused) => Err(crate::writes::problem(cluster, &requests, refused).await),
    }
}

/// Carries out a member plan: checks each write is one this change makes, dry-runs them, then
/// writes; then issues an API token the change asks for.
///
/// A new member's `uid` is known only once they are made, so the writes from their invitation on
/// are dry-run and written after them, with that `uid` filled in.
#[utoipa::path(post, path = "/api/v1/members/apply", tag = "members",
    operation_id = "applyMemberChange", request_body = MemberApply,
    responses((status = 200, body = MemberApplied),
              Problems<400>,
              Problems<403>,
              Problems<409>,
              Problems<422>))]
#[expect(
    clippy::disallowed_methods,
    reason = "a plan write carries the raw object of any kind"
)]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(apply): Json<MemberApply>,
) -> Result<Json<MemberApplied>, ApiError> {
    let cluster = cluster.as_ref();
    let namespace = state.settings.identity.namespace.as_str();
    let MemberApply { change, writes } = apply;
    crate::writes::in_scope(&writes, |w| out_of_scope(namespace, &change, w))?;
    let (requests, writes): (Vec<_>, Vec<_>) = writes.into_iter().partition(is_token_request);
    let requested = match requests.as_slice() {
        [] => None,
        [request] => Some(requested_token(request)?),
        [..] => return Err(bad("A member plan asks for one token at most.")),
    };
    let person = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    own_change(&person.username, &change)?;
    match &change {
        MemberChange::Invite { .. } => {
            current_invitations(cluster, namespace, username_of(&change), &writes).await?;
        }
        MemberChange::TokenAccess { name, .. }
        | MemberChange::RenewToken { name, .. }
        | MemberChange::DeleteToken { name } => api_token_account(cluster, name).await?,
        MemberChange::Access { .. }
        | MemberChange::Remove { .. }
        | MemberChange::CreateToken { .. } => {}
    }
    let mut writes = present(cluster, username_of(&change), writes).await?;
    let mut later = writes
        .iter()
        .position(|w| owner_uid(w) == Some(FILLED_AT_APPLY))
        .map_or_else(Vec::new, |at| writes.split_off(at));
    send(cluster, &writes).await?;
    if let Some(Write::Create { body }) = later.first_mut().map(|w| &mut w.write) {
        let user = user_object(cluster, namespace, username_of(&change))
            .await?
            .ok_or_else(|| {
                ApiError::from(Problem::new(
                    Kind::Conflict,
                    format!(
                        "{} is no longer a member. Plan the invitation again.",
                        username_of(&change)
                    ),
                ))
            })?;
        if let Some(uid) = body.pointer_mut("/metadata/ownerReferences/0/uid") {
            *uid = json!(user.metadata.uid);
        }
        send(cluster, &later).await?;
    }
    let invited = writes.iter().chain(&later).any(|w| {
        w.target.is(super::GROUP, "invitations") && matches!(w.write, Write::Create { .. })
    });
    if let Some(used) = &state.used
        && invited
    {
        used(zeabur_telemetry::Feature::MemberInvited);
    }
    let issued = match requested {
        Some((name, seconds)) => {
            let server = crate::settings::public_addresses::read(cluster, &state.settings)
                .await
                .api_server;
            Some(issue_token(cluster, name, seconds, server.as_deref()).await?)
        }
        None => None,
    };
    Ok(Json(MemberApplied { issued }))
}

/// Refuses an invitation plan made before another invitation of `username`: its link would stay
/// working beside the new one.
async fn current_invitations(
    cluster: &dyn Cluster,
    namespace: &str,
    username: &str,
    writes: &[ClusterWrite],
) -> Result<(), ApiError> {
    if user_object(cluster, namespace, username).await?.is_none() {
        return Ok(());
    }
    let deleted: BTreeSet<&str> = writes
        .iter()
        .filter(|w| {
            w.target.is(super::GROUP, "invitations") && matches!(w.write, Write::Delete { .. })
        })
        .map(|w| w.target.name.as_str())
        .collect();
    let directory = directory(cluster, namespace).await?;
    if directory
        .invitations
        .iter()
        .any(|i| i.spec.user == username && !deleted.contains(i.name()))
    {
        return Err(ApiError::from(Problem::new(
            Kind::Conflict,
            format!(
                "{username} got another invitation after this plan was made. Plan the invitation again."
            ),
        )));
    }
    Ok(())
}

/// Refuses a ServiceAccount that is not a Zeabur API token: it belongs to someone else.
async fn api_token_account(cluster: &dyn Cluster, name: &str) -> Result<(), ApiError> {
    let Some(account) = tokens::account(cluster, name).await? else {
        return Err(tokens::no_token(name));
    };
    if api_token::read(&account).is_none() {
        return Err(ApiError::from(Problem::new(
            Kind::Conflict,
            format!(
                "ServiceAccount {name} in {} is not a Zeabur API token.",
                api_token::NAMESPACE
            ),
        )));
    }
    Ok(())
}

/// The ServiceAccount and lifetime a `TokenRequest` write asks for.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn requested_token(request: &ClusterWrite) -> Result<(&str, i64), ApiError> {
    let Write::Create { body } = &request.write else {
        return Err(bad("A token request must be a create."));
    };
    let seconds = body
        .pointer("/spec/expirationSeconds")
        .and_then(Value::as_i64)
        .ok_or_else(|| bad("A token request needs spec.expirationSeconds."))?;
    api_token::check_seconds(seconds).map_err(tokens::refusal)?;
    Ok((request.target.name.as_str(), seconds))
}

/// Requests a token for `name`, then records its expiry; a failed record does not hide the token.
/// A ServiceAccount that is not a Zeabur API token belongs to someone else and gets none.
async fn issue_token(
    cluster: &dyn Cluster,
    name: &str,
    seconds: i64,
    server: Option<&str>,
) -> Result<IssuedTokenView, ApiError> {
    let namespace = api_token::NAMESPACE;
    api_token_account(cluster, name).await?;
    let token = cluster
        .request_token(namespace, name, seconds)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("a token for ServiceAccount {name} in {namespace}"),
                Denied::new(
                    "create",
                    "",
                    "serviceaccounts/token",
                    Some(namespace),
                    Some(name),
                ),
            )
        })?;
    let record = WriteRequest {
        target: account_target(name).object(),
        body: WriteBody::JsonPatch(json!(api_token::expiry_patch(name, token.expires_at))),
        dry_run: false,
    };
    let recorded = cluster.write(&record).await.is_ok();
    let holder = Holder::token(name);
    let start = access::bindings_for(cluster, &holder)
        .await
        .ok()
        .and_then(|bindings| tokens::start_namespace(&access::grants_of(&bindings, &holder)));
    let ca = tokens::root_ca(cluster).await;
    Ok(IssuedTokenView {
        kubeconfig: tokens::kubeconfig(
            name,
            &token.token,
            ca.as_deref(),
            start.as_deref(),
            server,
        )?,
        ca,
        name: name.to_owned(),
        namespace: namespace.to_owned(),
        token: token.token,
        expires_at: token.expires_at,
        recorded,
    })
}

#[cfg(test)]
mod tests {
    use zeabur_kube::k8s_openapi::jiff::Timestamp;

    use super::*;

    fn binding(project: &str, role: ProjectRole) -> Binding {
        Binding {
            holder: Holder::member("bob"),
            project: project.to_owned(),
            role: Some(role),
            uid: Some(format!("uid-{project}")),
        }
    }

    fn grant(project: &str, role: ProjectRole) -> ProjectGrant {
        ProjectGrant {
            project: project.to_owned(),
            role,
        }
    }

    fn listed(computed: &Computed) -> Vec<String> {
        computed
            .writes
            .iter()
            .map(|w| {
                let verb = match w.write {
                    Write::Create { .. } => "create",
                    Write::Delete { .. } => "delete",
                    Write::Patch { .. }
                    | Write::MergePatch { .. }
                    | Write::Apply { .. }
                    | Write::EphemeralContainers { .. } => "patch",
                };
                let t = &w.target;
                format!("{verb} {}/{}/{}", t.kind, t.namespace, t.name)
            })
            .collect()
    }

    #[test]
    fn a_role_change_deletes_before_it_creates_and_pins_what_it_deletes() {
        let mut computed = Computed::default();
        computed.baseline(&Holder::member("bob"), None);
        computed.bindings(
            &Holder::member("bob"),
            &[
                binding("shop", ProjectRole::Viewer),
                binding("blog", ProjectRole::Developer),
            ],
            &[
                grant("shop", ProjectRole::Developer),
                grant("blog", ProjectRole::Developer),
            ],
            None,
        );
        assert_eq!(
            listed(&computed),
            [
                "create ClusterRoleBinding//zeabur-member-bob",
                "delete RoleBinding/shop/zeabur-member-bob",
                "create RoleBinding/shop/zeabur-member-bob",
            ]
        );
        let writes = &computed.writes;
        assert!(
            matches!(&writes[1].write, Write::Delete { uid, .. } if uid.as_deref() == Some("uid-shop")),
            "a binding replaced is deleted only while it is the one read"
        );
        assert!(
            writes[1]
                .before_yaml
                .as_deref()
                .unwrap()
                .contains("zeabur-project-viewer")
        );
        assert!(
            writes[2]
                .after_yaml
                .as_deref()
                .unwrap()
                .contains("zeabur-project-developer")
        );
        assert_eq!(writes[0].target.namespace, "");
    }

    fn registry(held: bool) -> Registry {
        Registry {
            namespace: "zot".to_owned(),
            held: held.then(|| access::registry_binding("zot", &Holder::member("bob"))),
        }
    }

    /// A Developer anywhere may forward a port to the build registry, with a binding in its
    /// namespace only; a holder who is no longer a Developer loses it before anything is created.
    #[test]
    fn a_developer_gets_a_binding_in_the_registry_namespace_and_loses_it_with_the_role() {
        let bob = Holder::member("bob");
        let mut computed = Computed::default();
        computed.bindings(
            &bob,
            &[],
            &[grant("shop", ProjectRole::Developer)],
            Some(&registry(false)),
        );
        assert!(
            listed(&computed)
                .contains(&"create RoleBinding/zot/zeabur-registry-zeabur-member-bob".to_owned())
        );
        let made = computed
            .writes
            .iter()
            .find(|w| w.target.namespace == "zot")
            .and_then(|w| w.after_yaml.as_deref())
            .unwrap();
        assert!(made.contains(access::REGISTRY_ROLE) && made.contains("zeabur:bob"));

        let mut computed = Computed::default();
        computed.bindings(
            &bob,
            &[binding("shop", ProjectRole::Developer)],
            &[grant("shop", ProjectRole::Viewer)],
            Some(&registry(true)),
        );
        let ops = listed(&computed);
        assert_eq!(
            ops.first().map(String::as_str),
            Some("delete RoleBinding/zot/zeabur-registry-zeabur-member-bob")
        );
        assert!(
            !ops.iter()
                .any(|op| op.starts_with("create RoleBinding/zot/"))
        );

        for (wanted, held) in [
            (vec![grant("shop", ProjectRole::Viewer)], false),
            (vec![grant("shop", ProjectRole::Developer)], true),
        ] {
            let mut computed = Computed::default();
            computed.bindings(&bob, &[], &wanted, Some(&registry(held)));
            assert!(
                !listed(&computed).iter().any(|op| op.contains("/zot/")),
                "{wanted:?}"
            );
        }
    }

    #[test]
    fn a_held_baseline_is_not_created_again() {
        let mut computed = Computed::default();
        computed.baseline(&Holder::member("bob"), Some(&ClusterRoleBinding::default()));
        assert_eq!(computed.writes, []);
    }

    #[test]
    fn making_an_admin_patches_the_account_type_and_shows_both_sides() {
        let user = json!({
            "apiVersion": "identity.zeabur.com/v1alpha1", "kind": "User",
            "metadata": {"name": "bob", "namespace": "ns", "uid": "u", "resourceVersion": "7"},
            "spec": {"username": "bob", "groups": []}
        });
        let user: User = serde_json::from_value(user).unwrap();
        let mut computed = Computed::default();
        computed.patch_admin("ns", &user, true);
        computed.patch_admin("ns", &user, false);
        assert_eq!(listed(&computed), ["patch User/ns/bob"]);
        let writes = &computed.writes;
        assert!(
            matches!(&writes[0].write, Write::Patch { operations } if operations.contains(
                &json!({"op": "test", "path": "/metadata/resourceVersion", "value": "7"})
            )),
            "the patch holds only while the User is the one read"
        );
        let after = writes[0].after_yaml.as_deref().unwrap();
        assert!(after.contains("accountType: Admin"), "{after}");
        assert!(!writes[0].before_yaml.as_deref().unwrap().contains("Admin"));
    }

    fn invitation_write(owner_uid: &str) -> ClusterWrite {
        let owner = ObjectMeta {
            name: Some("cy".to_owned()),
            uid: Some(owner_uid.to_owned()),
            ..ObjectMeta::default()
        };
        let made = made_invitation("ns", &owner, Timestamp::UNIX_EPOCH, INVITE_SECONDS).unwrap();
        let body = to_json(&made.invitation).unwrap();
        assert_eq!(
            body["spec"]["tokenHash"],
            zeabur_identity_api::token_hash(made.token.as_bytes()),
            "the write carries the hash of the token the link holds"
        );
        ClusterWrite::create(
            identity_target(IdentityKind::Invitation, "ns", made.invitation.name()),
            body.clone(),
            &body,
        )
    }

    #[test]
    fn a_member_apply_takes_only_the_writes_its_change_makes() {
        let invite = MemberChange::Invite {
            username: "cy".to_owned(),
            display_name: None,
            admin: false,
            projects: Vec::new(),
        };
        let remove = MemberChange::Remove {
            username: "cy".to_owned(),
        };
        let invitation = invitation_write(FILLED_AT_APPLY);
        assert_eq!(out_of_scope("ns", &invite, &invitation), None);
        assert_eq!(owner_uid(&invitation), Some(FILLED_AT_APPLY));
        assert!(
            out_of_scope("ns", &remove, &invitation).is_some(),
            "removing a member makes no invitation"
        );
        let mut moved = invitation.clone();
        moved.target.namespace = "other".to_owned();
        assert!(out_of_scope("ns", &invite, &moved).is_some());
        let mut for_another = invitation.clone();
        if let Write::Create { body } = &mut for_another.write {
            body["spec"]["user"] = json!("bob");
        }
        assert!(out_of_scope("ns", &invite, &for_another).is_some());
        let mut filled = invitation;
        filled.fill = Some(zeabur_plan::Fill::DeployKey);
        assert!(out_of_scope("ns", &invite, &filled).is_some());
        let secret = ClusterWrite::delete(
            WriteTarget::of(&ResourceRef::new("", "v1", "secrets", "Secret"), "ns", "cy"),
            None,
            None,
        );
        assert!(out_of_scope("ns", &remove, &secret).is_some());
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
}
