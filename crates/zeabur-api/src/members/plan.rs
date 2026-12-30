//! Members' changes as plans: inviting someone, changing what a member may do and removing one are
//! planned first, then applied as the writes the plan returned (see [`crate::writes`]).
//!
//! Each write carries the precondition of the object it read: a deletion its `uid`, a patch a
//! `test` of its `uid` and `resourceVersion`, so an object changed since the plan is refused. An
//! invitation's token is made at planning: its hash is in the `Invitation` write and its link in
//! the plan, which works once the writes are applied.
//!
//! API tokens ([`super::tokens`]) and connected apps ([`super::apps`]) are planned the same way.

use std::collections::BTreeSet;

use axum::extract::State;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use zeabur_core::message::Message;
use zeabur_core::problem::{AppliedObject, Denied, FailedWrite, Kind, Problem};
use zeabur_identity_api::invitation::Invitation;
use zeabur_identity_api::user::User;
use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, ServiceAccount};
use zeabur_kube::k8s_openapi::api::rbac::v1::{RoleRef, Subject};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ResourceRef, WriteBody, WriteRequest};
use zeabur_plan::members::{self, ClusterRoleBinding, MemberChange, Refusal, RoleBinding};
use zeabur_plan::{FILLED_AT_APPLY, Fill, Write, api_token};

use super::access::{self, Binding, Holder, ProjectGrant, ProjectRole, RBAC_GROUP, Step};
use super::apps::{self, AppCredentials};
use super::directory::{IdentityKind, Named, Read, read, read_error, setup_links};
use super::handlers::{directory, issuer_of};
use super::tokens::{self, IssuedTokenView};
use super::writes::{
    INVITE_SECONDS, SetupLinkView, admin_patch, bad, end_others, is_username, link,
    made_invitation, new_user, refuse, user_object,
};
use crate::error::{ApiError, Problems, read_problem, to_json};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::settings::{IdentitySettings, ServiceAddress};
use crate::writes::{ClusterWrite, WriteTarget, yaml};

/// The API group of a `TokenRequest`, the `serviceaccounts/token` subresource.
const TOKEN_REQUEST_GROUP: &str = "authentication.k8s.io";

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
    /// For a connected app, or one with a new secret: what to enter in the app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppCredentials>,
}

/// The writes a change needs.
#[derive(Debug, Clone, Default)]
pub(crate) struct Computed {
    pub(crate) writes: Vec<ClusterWrite>,
    link: Option<SetupLinkView>,
    new_member: bool,
}

/// The roles asked for, checked against the request and what the chart installed.
pub(crate) fn wanted_projects(
    admin: bool,
    projects: &[ProjectGrant],
    offered: bool,
) -> Result<Vec<ProjectGrant>, ApiError> {
    members::wanted_projects(admin, projects, offered).map_err(refused)
}

/// A refusal of the plan library as the problem the interface words.
fn refused(refusal: Refusal) -> ApiError {
    match refusal {
        Refusal::Bad(detail) => bad(detail),
        Refusal::Refused { detail, fix, key } => refuse(detail, fix, key),
    }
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

    /// A patch that only tests that `object` is the one read, so what follows is refused once it is
    /// gone; with `version`, also once it changed.
    fn still<T: Serialize>(
        &mut self,
        target: WriteTarget,
        object: &T,
        uid: Option<&String>,
        version: Option<&String>,
    ) {
        let shown = plain(object);
        let operations = version
            .map(|v| json!({"op": "test", "path": "/metadata/resourceVersion", "value": v}))
            .into_iter()
            .collect();
        self.writes.push(ClusterWrite::new(
            target,
            Write::patch(uid.map(String::as_str), operations),
            Some(&shown),
            Some(&shown),
        ));
    }

    /// The baseline binding, created when it is not there yet and replaced when it does not give
    /// the holder the baseline role.
    fn baseline(&mut self, holder: &Holder, held: Option<&ClusterRoleBinding>) {
        let wanted = access::baseline_binding(holder);
        if held.is_some_and(|held| {
            held.role_ref == wanted.role_ref && holder.named_in(held.subjects.as_deref(), None)
        }) {
            return;
        }
        let target = WriteTarget::of(
            &ResourceRef::of::<ClusterRoleBinding>(),
            "",
            &holder.binding_name(),
        );
        if let Some(held) = held {
            self.delete(target.clone(), held.metadata.uid.clone(), Some(plain(held)));
        }
        self.create(target, plain(wanted));
    }

    /// The project bindings that take `current` to `wanted`, and the binding in the build
    /// registry's namespace while `wanted` holds a Developer role.
    fn bindings(
        &mut self,
        holder: &Holder,
        current: &[Binding],
        wanted: &[ProjectGrant],
        registry: Option<&Registry>,
    ) {
        let steps = access::steps(holder, current, wanted);
        self.steps(holder, steps, access::reaches_registry(wanted), registry);
    }

    /// Makes `steps`, with the binding in the build registry's namespace while the holder
    /// `reaches` it. The deletions after the last create stay last, so a refused create leaves the
    /// holder what they had.
    fn steps(
        &mut self,
        holder: &Holder,
        mut steps: Vec<Step>,
        reaches: bool,
        registry: Option<&Registry>,
    ) {
        let last = steps
            .iter()
            .rposition(|step| matches!(step, Step::Create(_)));
        let unwanted = steps.split_off(last.map_or(0, |last| last + 1));
        for step in steps {
            self.step(holder, step);
        }
        let registry = registry.map(|registry| {
            let name = holder.registry_binding_name();
            let bindings = ResourceRef::of::<RoleBinding>();
            let target = WriteTarget::of(&bindings, &registry.namespace, &name);
            (registry, target)
        });
        if let Some((registry, target)) = &registry
            && reaches
        {
            let wanted = access::registry_binding(&registry.namespace, holder);
            let held = registry.held.as_ref();
            let gives = held.is_some_and(|held| {
                held.role_ref == wanted.role_ref
                    && holder.named_in(held.subjects.as_deref(), Some(&registry.namespace))
            });
            if !gives {
                if let Some(held) = held {
                    let uid = held.metadata.uid.clone();
                    self.delete(target.clone(), uid, Some(plain(held)));
                }
                self.create(target.clone(), plain(wanted));
            }
        }
        for step in unwanted {
            self.step(holder, step);
        }
        if let Some((registry, target)) = registry
            && let Some(held) = &registry.held
            && !reaches
        {
            self.delete(target, held.metadata.uid.clone(), Some(plain(held)));
        }
    }

    fn step(&mut self, holder: &Holder, step: Step) {
        let bindings = ResourceRef::of::<RoleBinding>();
        match step {
            Step::Create(grant) => self.create(
                WriteTarget::of(
                    &bindings,
                    &grant.project,
                    &holder.project_binding_name(grant.role),
                ),
                plain(access::role_binding(&grant.project, holder, grant.role)),
            ),
            Step::Delete(binding) => {
                let before = binding.role.map(|role| {
                    let mut before = access::role_binding(&binding.project, holder, role);
                    before.metadata.name = Some(binding.name.clone());
                    plain(before)
                });
                self.delete(
                    WriteTarget::of(&bindings, &binding.project, &binding.name),
                    binding.uid,
                    before,
                );
            }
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
            Write::patch(user.metadata.uid.as_deref(), operations),
            Some(&before),
            Some(&after),
        ));
    }
}

pub(crate) fn identity_target(kind: IdentityKind, namespace: &str, name: &str) -> WriteTarget {
    WriteTarget::of(&kind.resource(), namespace, name)
}

/// A typed object as a raw `Value`, as a write carries it.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
pub(crate) fn plain(object: impl Serialize) -> Value {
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
pub(crate) async fn get<K: kube::Resource + DeserializeOwned>(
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

async fn compute(
    state: &AppState,
    cluster: &dyn Cluster,
    person: &str,
    change: &MemberChange,
) -> Result<Computed, ApiError> {
    members::own_change(person, change).map_err(refused)?;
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
        MemberChange::Project {
            username,
            project,
            role,
        } => project_change(identity, cluster, registry, username, project, *role).await,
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
        MemberChange::ConnectApp { .. }
        | MemberChange::EditApp { .. }
        | MemberChange::ReplaceAppSecret { .. }
        | MemberChange::DisconnectApp { .. } => Ok(Computed {
            writes: apps::compute(cluster, identity, change).await?,
            ..Computed::default()
        }),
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
        problem.summary = Message::new("apiTokens.taken");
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
    let mut computed = Computed::default();
    let meta = &account.metadata;
    computed.still(
        account_target(name),
        &account,
        meta.uid.as_ref(),
        meta.resource_version.as_ref(),
    );
    computed.writes.push(token_request(name, seconds));
    Ok(computed)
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

/// The token's bindings as wanted: a role in each of `projects`.
async fn token_access(
    cluster: &dyn Cluster,
    registry: Option<&str>,
    computed: &mut Computed,
    name: &str,
    projects: &[ProjectGrant],
) -> Result<(), ApiError> {
    let holder = Holder::token(name);
    let current = access::bindings_for(cluster, &holder).await?;
    let registry = registry_of(cluster, &holder, registry).await?;
    computed.bindings(&holder, &current, projects, registry.as_ref());
    Ok(())
}

/// Refuses a new member whose username an existing `User` with another object name has: the two
/// would be one person to Kubernetes.
async fn username_is_free(
    cluster: &dyn Cluster,
    namespace: &str,
    username: &str,
) -> Result<(), ApiError> {
    let kind = IdentityKind::User;
    let users = match read::<User>(cluster, namespace, kind).await {
        Ok(Read::Objects(users)) => users.objects,
        Ok(Read::NotInstalled) => Vec::new(),
        Err(error) => return Err(read_error(error, namespace, kind)),
    };
    let Some(user) = users.iter().find(|user| user.spec.username == username) else {
        return Ok(());
    };
    let object = user.name();
    let mut problem = Problem::new(
        Kind::Conflict,
        format!("The User {object} already has the username {username}."),
    );
    problem.summary = Message::new("members.usernameTaken")
        .with("name", username)
        .with("object", object);
    problem.fix_for_occasion(
        format!("Choose another username, or invite {object}."),
        Message::new("members.usernameTaken.fix").with("object", object),
    );
    Err(ApiError::from(problem))
}

/// An invitation: the member made first when new, the `Invitation` with the hash of a token
/// made now, then the member's earlier invitations deleted, so an older link stops working only
/// once the new one exists. The invitation's owner is the member's `User`; the `uid` of one the
/// plan makes is filled in at apply.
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
        // Refused when the member is removed meanwhile: the invitation would belong to nobody.
        computed.still(
            identity_target(IdentityKind::User, namespace, username),
            &user,
            user.metadata.uid.as_ref(),
            None,
        );
        user.metadata
    } else {
        username_is_free(cluster, namespace, username).await?;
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
    if computed.new_member
        && let Some(invitation) = computed.writes.last_mut()
    {
        invitation.fill = Some(Fill::OwnerUid);
    }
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

/// The writes that give `username` `role` in `project`, or no role there. The member's other
/// projects are read only for the build registry.
async fn project_change(
    identity: &IdentitySettings,
    cluster: &dyn Cluster,
    registry: Option<&str>,
    username: &str,
    project: &str,
    role: Option<ProjectRole>,
) -> Result<Computed, ApiError> {
    let Some(user) = user_object(cluster, &identity.namespace, username).await? else {
        return Err(no_member(username));
    };
    let grant = role.map(|role| ProjectGrant {
        project: project.to_owned(),
        role,
    });
    let admin = admin_patch(&user, true).is_none();
    let wanted = wanted_projects(admin, grant.as_slice(), identity.project_roles)?;
    let holder = Holder::member(username);
    let (here, elsewhere): (Vec<Binding>, Vec<Binding>) = access::bindings_for(cluster, &holder)
        .await?
        .into_iter()
        .partition(|binding| binding.project == project);
    let held = baseline_of(cluster, &holder).await?;
    let registry = registry_of(cluster, &holder, registry).await?;
    let reaches = access::reaches_registry(&wanted)
        || access::reaches_registry(&access::grants_of(&elsewhere, &holder));
    let mut computed = Computed::default();
    if !wanted.is_empty() {
        computed.baseline(&holder, held.as_ref());
    }
    computed.steps(
        &holder,
        access::steps(&holder, &here, &wanted),
        reaches,
        registry.as_ref(),
    );
    Ok(computed)
}

/// The role bindings go first, since they give access until they are gone. Then the `User`: Zeabur
/// Identity refuses the sessions, passkeys and links of a `User` that is gone, and the garbage
/// collector deletes them by their owner reference [k8s-gc].
///
/// [k8s-gc]: https://kubernetes.io/docs/concepts/architecture/garbage-collection/#owners-dependents
async fn remove(
    identity: &IdentitySettings,
    cluster: &dyn Cluster,
    registry: Option<&str>,
    username: &str,
) -> Result<Computed, ApiError> {
    let namespace = identity.namespace.as_str();
    let Some(user) = user_object(cluster, namespace, username).await? else {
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
    if user
        .metadata
        .finalizers
        .as_ref()
        .is_some_and(|finalizers| !finalizers.is_empty())
    {
        delete_sign_ins(cluster, namespace, username, &mut computed).await?;
    }
    computed.delete(
        identity_target(IdentityKind::User, namespace, user.name()),
        user.metadata.uid.clone(),
        Some(plain(&user)),
    );
    Ok(computed)
}

/// Deletes each of `username`'s links, ways to sign in and sessions, for a `User` with finalizers:
/// it stays, and Zeabur Identity accepts them, until the finalizers are gone [k8s-finalizers].
///
/// [k8s-finalizers]: https://kubernetes.io/docs/concepts/overview/working-with-objects/finalizers/
async fn delete_sign_ins(
    cluster: &dyn Cluster,
    namespace: &str,
    username: &str,
    computed: &mut Computed,
) -> Result<(), ApiError> {
    let directory = directory(cluster, namespace).await?;
    directory.all_read(namespace, username)?;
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
    Ok(())
}

fn username_of(change: &MemberChange) -> &str {
    match change {
        MemberChange::Invite { username, .. }
        | MemberChange::Access { username, .. }
        | MemberChange::Project { username, .. }
        | MemberChange::Remove { username } => username.trim(),
        MemberChange::CreateToken { name, .. }
        | MemberChange::TokenAccess { name, .. }
        | MemberChange::RenewToken { name, .. }
        | MemberChange::DeleteToken { name }
        | MemberChange::ConnectApp { name, .. } => name,
        MemberChange::EditApp { client_id, .. }
        | MemberChange::ReplaceAppSecret { client_id }
        | MemberChange::DisconnectApp { client_id } => client_id,
    }
}

/// Whose bindings a change writes; `None` for an app, which has none.
fn holder_of(change: &MemberChange) -> Option<Holder> {
    match change {
        MemberChange::Invite { .. }
        | MemberChange::Access { .. }
        | MemberChange::Project { .. }
        | MemberChange::Remove { .. } => Some(Holder::member(username_of(change))),
        MemberChange::CreateToken { .. }
        | MemberChange::TokenAccess { .. }
        | MemberChange::RenewToken { .. }
        | MemberChange::DeleteToken { .. } => Some(Holder::token(username_of(change))),
        MemberChange::ConnectApp { .. }
        | MemberChange::EditApp { .. }
        | MemberChange::ReplaceAppSecret { .. }
        | MemberChange::DisconnectApp { .. } => None,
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
    apps::check(cluster.as_ref(), &state.settings.identity, &change).await?;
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
    let target = &write.target;
    if !matches!(
        (&write.fill, target.plural.as_str()),
        (None, _) | (Some(Fill::OwnerUid), "invitations")
    ) {
        return Some("a member plan fills in only the owner of an invitation");
    }
    let name = username_of(change);
    let Some(holder) = holder_of(change) else {
        return (!apps::makes(namespace, change, write))
            .then_some("a change to an app does not make that write");
    };
    let creates = matches!(write.write, Write::Create { .. });
    let deletes = matches!(write.write, Write::Delete { .. });
    let inviting = matches!(change, MemberChange::Invite { .. });
    let fits = if target.group() == super::GROUP {
        target.namespace == namespace
            && match target.plural.as_str() {
                "users" => {
                    target.name == name
                        && match change {
                            MemberChange::Invite { .. } => creates || tests_only(write),
                            MemberChange::Access { .. } => {
                                matches!(write.write, Write::Patch { .. })
                            }
                            MemberChange::Remove { .. } => deletes,
                            MemberChange::Project { .. }
                            | MemberChange::CreateToken { .. }
                            | MemberChange::TokenAccess { .. }
                            | MemberChange::RenewToken { .. }
                            | MemberChange::DeleteToken { .. }
                            | MemberChange::ConnectApp { .. }
                            | MemberChange::EditApp { .. }
                            | MemberChange::ReplaceAppSecret { .. }
                            | MemberChange::DisconnectApp { .. } => false,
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
        matches!(holder, Holder::Member(_))
            && target.name == holder.binding_name()
            && (deletes || binds_alone(write, &holder, &[access::BASELINE_ROLE]))
    } else if target.is(RBAC_GROUP, "rolebindings") {
        // A deletion may name a binding of any name: `present` reads whose it is.
        target.name == holder.registry_binding_name()
            && (deletes || binds_alone(write, &holder, &[access::REGISTRY_ROLE]))
            || in_project(change, &target.namespace)
                && (deletes
                    || ProjectRole::ALL.into_iter().any(|role| {
                        target.name == holder.project_binding_name(role)
                            && binds_alone(write, &holder, &[role.cluster_role()])
                    }))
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
                | MemberChange::Project { .. }
                | MemberChange::Remove { .. }
                | MemberChange::TokenAccess { .. }
                | MemberChange::ConnectApp { .. }
                | MemberChange::EditApp { .. }
                | MemberChange::ReplaceAppSecret { .. }
                | MemberChange::DisconnectApp { .. } => false,
            }
    };
    (!fits).then_some("a member plan does not make that write")
}

/// Whether `change` may write project bindings in `namespace`.
fn in_project(change: &MemberChange, namespace: &str) -> bool {
    !matches!(change, MemberChange::Project { project, .. } if project != namespace)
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

/// Whether `write` makes an invitation for `username`, owned by their `User`.
fn invites(write: &ClusterWrite, username: &str) -> bool {
    let Write::Create { body } = &write.write else {
        return false;
    };
    let Ok(invitation) = Invitation::deserialize(body) else {
        return false;
    };
    invitation.spec.user == username
        && matches!(zeabur_graph::OwnerGraph::references(&invitation.metadata), [owner]
            if owner.kind == "User" && owner.name == username)
}

/// Whether `write` changes nothing: a patch that only tests the object as read.
fn tests_only(write: &ClusterWrite) -> bool {
    matches!(&write.write, Write::Patch { operations, .. }
        if operations.iter().all(|op| op["op"] == "test"))
}

/// `writes` without the deletions of objects already gone. A deletion of an invitation, passkey,
/// grant or role binding is refused when the object, read now as the person, belongs to another
/// than `holder`.
///
/// A change of role replaces a project binding by one of another name. Where one is gone, the
/// holder's bindings there now go instead, except the one `change` wants [`replacements`].
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
async fn present(
    state: &AppState,
    cluster: &dyn Cluster,
    change: &MemberChange,
    writes: Vec<ClusterWrite>,
) -> Result<Vec<ClusterWrite>, ApiError> {
    let username = username_of(change);
    let holder = holder_of(change);
    let mut kept = Vec::new();
    let mut gone = BTreeSet::new();
    let mut gone_at = 0;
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
        let project_binding = holder.as_ref().is_some_and(|holder| {
            target.is(RBAC_GROUP, "rolebindings") && target.name != holder.registry_binding_name()
        });
        let Some(found) = found else {
            if project_binding {
                if gone.is_empty() {
                    gone_at = kept.len();
                }
                gone.insert(target.namespace.clone());
            }
            continue;
        };
        let member_owned = target.group() == super::GROUP
            && matches!(
                target.plural.as_str(),
                "invitations" | "credentials" | "grants"
            );
        let another = (member_owned
            && found.data.pointer("/spec/user").and_then(Value::as_str) != Some(username))
            || (project_binding && Holder::of(&found.metadata) != holder);
        if another {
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
    if !gone.is_empty() {
        let mut more = replacements(state, cluster, change, &gone).await?;
        more.retain(|write| !kept.iter().any(|planned| planned.target == write.target));
        kept.splice(gone_at..gone_at, more);
    }
    Ok(kept)
}

/// The deletions that leave the holder of `change` only the role it wants in `projects`, and in the
/// build registry's namespace no binding that no role needs.
async fn replacements(
    state: &AppState,
    cluster: &dyn Cluster,
    change: &MemberChange,
    projects: &BTreeSet<String>,
) -> Result<Vec<ClusterWrite>, ApiError> {
    let wanted = wanted_by(change);
    let Some(holder) = holder_of(change) else {
        return Ok(Vec::new());
    };
    let registry = registry_namespace(cluster, state.settings.builds.registry.as_deref()).await?;
    let registry = registry_of(cluster, &holder, registry.as_deref()).await?;
    let (here, elsewhere): (Vec<Binding>, Vec<Binding>) = access::bindings_for(cluster, &holder)
        .await?
        .into_iter()
        .partition(|binding| projects.contains(&binding.project));
    let reaches = access::reaches_registry(&wanted)
        || access::reaches_registry(&access::grants_of(&elsewhere, &holder));
    let mut computed = Computed::default();
    computed.steps(
        &holder,
        access::steps(&holder, &here, &wanted),
        reaches,
        registry.as_ref(),
    );
    computed
        .writes
        .retain(|write| matches!(write.write, Write::Delete { .. }));
    Ok(computed.writes)
}

/// The project roles `change` asks for.
fn wanted_by(change: &MemberChange) -> Vec<ProjectGrant> {
    match change {
        MemberChange::Invite { projects, .. }
        | MemberChange::Access { projects, .. }
        | MemberChange::CreateToken { projects, .. }
        | MemberChange::TokenAccess { projects, .. } => projects.clone(),
        MemberChange::Project { project, role, .. } => role
            .map(|role| ProjectGrant {
                project: project.clone(),
                role,
            })
            .into_iter()
            .collect(),
        MemberChange::Remove { .. }
        | MemberChange::RenewToken { .. }
        | MemberChange::DeleteToken { .. }
        | MemberChange::ConnectApp { .. }
        | MemberChange::EditApp { .. }
        | MemberChange::ReplaceAppSecret { .. }
        | MemberChange::DisconnectApp { .. } => Vec::new(),
    }
}

/// Carries out a member plan: checks each write is one this change makes, sends them, then issues
/// an API token the change asks for.
#[utoipa::path(post, path = "/api/v1/members/apply", tag = "members",
    operation_id = "applyMemberChange", request_body = MemberApply,
    responses((status = 200, body = MemberApplied),
              Problems<400>,
              Problems<403>,
              Problems<409>,
              Problems<422>))]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(apply): Json<MemberApply>,
) -> Result<Json<MemberApplied>, ApiError> {
    let shared = cluster;
    let cluster = shared.as_ref();
    let namespace = state.settings.identity.namespace.as_str();
    let MemberApply { change, writes } = apply;
    apps::check(cluster, &state.settings.identity, &change).await?;
    crate::writes::in_scope(&writes, |w| out_of_scope(namespace, &change, w))?;
    let (requests, mut writes): (Vec<_>, Vec<_>) = writes.into_iter().partition(is_token_request);
    let requested = match requests.as_slice() {
        [] => None,
        [request] => Some(requested_token(request)?),
        [..] => return Err(bad("A member plan asks for one token at most.")),
    };
    let person = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    members::own_change(&person.username, &change).map_err(refused)?;
    match &change {
        MemberChange::TokenAccess { name, .. }
        | MemberChange::RenewToken { name, .. }
        | MemberChange::DeleteToken { name } => {
            api_token_account(cluster, name).await?;
        }
        MemberChange::Invite { .. }
        | MemberChange::Access { .. }
        | MemberChange::Project { .. }
        | MemberChange::Remove { .. }
        | MemberChange::CreateToken { .. }
        | MemberChange::ConnectApp { .. }
        | MemberChange::EditApp { .. }
        | MemberChange::ReplaceAppSecret { .. }
        | MemberChange::DisconnectApp { .. } => {}
    }
    let app = apps::fill(&change, &mut writes)?;
    let writes = present(&state, cluster, &change, writes).await?;
    zeabur_apply::to_end(async move {
        let cluster = shared.as_ref();
        let namespace = state.settings.identity.namespace.as_str();
        let applied = zeabur_apply::run(cluster, &zeabur_apply::steps(&writes)).await?;
        let invitation = writes.iter().rfind(|w| {
            w.target.is(super::GROUP, "invitations") && matches!(w.write, Write::Create { .. })
        });
        if let Some(invitation) = invitation {
            if let Some(used) = &state.used {
                used(zeabur_telemetry::Feature::MemberInvited);
            }
            // The plan deletes the links it read; another one may be made since.
            let made = &invitation.target.name;
            if let Err(error) = end_others(cluster, namespace, username_of(&change), made).await {
                return Err(crate::writes::after(error, applied));
            }
        }
        let issued = match requested {
            Some((name, seconds)) => {
                let (addresses, _) =
                    crate::settings::public_addresses::read(cluster, &state.settings).await;
                let server = addresses.api_server;
                Some(
                    issue_token(cluster, &name, seconds, server.as_deref(), applied.len())
                        .await
                        .map_err(|error| crate::writes::after(error, applied))?,
                )
            }
            None => None,
        };
        Ok(Json(MemberApplied { issued, app }))
    })
    .await
}

/// The API token `name`. Refuses a ServiceAccount that is not one: it belongs to someone else.
async fn api_token_account(
    cluster: &dyn Cluster,
    name: &str,
) -> Result<api_token::Token, ApiError> {
    let Some(account) = tokens::account(cluster, name).await? else {
        return Err(tokens::no_token(name));
    };
    api_token::read(&account).ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::Conflict,
            format!(
                "ServiceAccount {name} in {} is not a Zeabur API token.",
                api_token::NAMESPACE
            ),
        ))
    })
}

/// The ServiceAccount and lifetime a `TokenRequest` write asks for.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn requested_token(request: &ClusterWrite) -> Result<(String, i64), ApiError> {
    let Write::Create { body } = &request.write else {
        return Err(bad("A token request must be a create."));
    };
    let seconds = body
        .pointer("/spec/expirationSeconds")
        .and_then(Value::as_i64)
        .ok_or_else(|| bad("A token request needs spec.expirationSeconds."))?;
    api_token::check_seconds(seconds).map_err(tokens::refusal)?;
    Ok((request.target.name.clone(), seconds))
}

/// Requests a token for `name`, then records when the last token of `name` expires, since the
/// earlier ones keep working; a failed record does not hide the token.
/// A ServiceAccount that is not a Zeabur API token belongs to someone else and gets none. The
/// request is the write `step` of the plan.
async fn issue_token(
    cluster: &dyn Cluster,
    name: &str,
    seconds: i64,
    server: Option<&str>,
    step: usize,
) -> Result<IssuedTokenView, ApiError> {
    let namespace = api_token::NAMESPACE;
    let earlier = api_token_account(cluster, name).await?.expires_at;
    let token = cluster
        .request_token(namespace, name, seconds)
        .await
        .map_err(|e| {
            let lost = e.is_lost();
            let mut problem = read_problem(
                e,
                &format!("a token for ServiceAccount {name} in {namespace}"),
                Denied::new(
                    "create",
                    "",
                    "serviceaccounts/token",
                    Some(namespace),
                    Some(name),
                ),
            );
            let object = AppliedObject {
                verb: "create".to_owned(),
                api_version: format!("{TOKEN_REQUEST_GROUP}/v1"),
                kind: "TokenRequest".to_owned(),
                namespace: Some(namespace.to_owned()),
                name: name.to_owned(),
                resource_version: None,
                uid: None,
                generation: None,
            };
            problem.0.unknown = lost.then(|| object.clone());
            problem.0.failed = Some(FailedWrite {
                step,
                dry_run: false,
                object,
            });
            problem
        })?;
    let record = WriteRequest {
        target: account_target(name).object(),
        body: WriteBody::JsonPatch(json!(api_token::expiry_patch(
            name,
            earlier.map_or(token.expires_at, |earlier| earlier.max(token.expires_at)),
        ))),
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
            name: "zeabur-member-bob".to_owned(),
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
    fn a_role_change_creates_before_it_deletes_and_pins_what_it_deletes() {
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
                "create RoleBinding/shop/zeabur-member-bob:developer",
                "delete RoleBinding/shop/zeabur-member-bob",
            ]
        );
        let writes = &computed.writes;
        assert!(
            matches!(&writes[2].write, Write::Delete { uid, .. } if uid.as_deref() == Some("uid-shop")),
            "a binding replaced is deleted only while it is the one read"
        );
        assert!(
            writes[2]
                .before_yaml
                .as_deref()
                .unwrap()
                .contains("zeabur-project-viewer")
        );
        assert!(
            writes[1]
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
    /// namespace only; a holder who is no longer a Developer loses it.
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
            ops.last().map(String::as_str),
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
        let bob = Holder::member("bob");
        let held = access::baseline_binding(&bob);
        computed.baseline(&bob, Some(&held));
        assert_eq!(computed.writes, []);
    }

    /// Given bindings that were edited by hand and no longer name the holder, when their access is
    /// saved, then each is replaced under its own name.
    #[test]
    fn bindings_that_do_not_name_the_holder_are_replaced() {
        let bob = Holder::member("bob");
        let mut computed = Computed::default();
        let mut baseline = access::baseline_binding(&bob);
        baseline.subjects = None;
        computed.baseline(&bob, Some(&baseline));
        let mut registry = registry(true);
        registry.held.as_mut().unwrap().subjects = Some(Holder::member("cy").subjects());
        let mut project = access::role_binding("shop", &bob, ProjectRole::Developer);
        project.subjects = Some(Vec::new());
        computed.bindings(
            &bob,
            &members::bindings_of(vec![project]),
            &[grant("shop", ProjectRole::Developer)],
            Some(&registry),
        );
        assert_eq!(
            listed(&computed),
            [
                "delete ClusterRoleBinding//zeabur-member-bob",
                "create ClusterRoleBinding//zeabur-member-bob",
                "delete RoleBinding/shop/zeabur-member-bob:developer",
                "create RoleBinding/shop/zeabur-member-bob:developer",
                "delete RoleBinding/zot/zeabur-registry-zeabur-member-bob",
                "create RoleBinding/zot/zeabur-registry-zeabur-member-bob",
            ]
        );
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
            matches!(&writes[0].write, Write::Patch { operations, .. } if operations.contains(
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
        let mut for_new = invitation.clone();
        for_new.fill = Some(Fill::OwnerUid);
        assert_eq!(out_of_scope("ns", &invite, &for_new), None);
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
        filled.fill = Some(Fill::DeployKey);
        assert!(out_of_scope("ns", &invite, &filled).is_some());
        let secret = ClusterWrite::delete(
            WriteTarget::of(&ResourceRef::new("", "v1", "secrets", "Secret"), "ns", "cy"),
            None,
            None,
        );
        assert!(out_of_scope("ns", &remove, &secret).is_some());
    }
}
