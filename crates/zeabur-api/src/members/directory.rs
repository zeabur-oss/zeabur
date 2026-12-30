//! Reading Zeabur Identity's people: the objects, and the views made from them.

use kube::Resource;
use serde::Serialize;
use serde::de::DeserializeOwned;
use utoipa::ToSchema;
use zeabur_core::message::Message;
use zeabur_core::problem::{Denied, Kind, Problem, Status};
use zeabur_graph::OwnerGraph;
use zeabur_identity_api::credential::{Credential, CredentialKind};
use zeabur_identity_api::grant::Grant;
use zeabur_identity_api::invitation::Invitation;
use zeabur_identity_api::upstream::ExternalId;
use zeabur_identity_api::user::{AccountType, User};
use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterError, DynamicObject, ResourceRef};
use zeabur_model::{AccessReview, Listed, ObjectReference};

use super::access::ProjectGrant;
use super::{API_VERSION, DEPLOYMENT, GROUP, USER_PREFIX, VERSION};
use crate::error::{ApiError, list_read, read_problem};
use crate::settings::IdentitySettings;

/// One of Zeabur Identity's kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdentityKind {
    User,
    Credential,
    Invitation,
    Grant,
    OAuthClient,
}

impl IdentityKind {
    pub(crate) const fn kind(self) -> &'static str {
        match self {
            Self::User => "User",
            Self::Credential => "Credential",
            Self::Invitation => "Invitation",
            Self::Grant => "Grant",
            Self::OAuthClient => "OAuthClient",
        }
    }

    pub(crate) const fn plural(self) -> &'static str {
        match self {
            Self::User => "users",
            Self::Credential => "credentials",
            Self::Invitation => "invitations",
            Self::Grant => "grants",
            Self::OAuthClient => "oauthclients",
        }
    }

    pub(crate) fn resource(self) -> ResourceRef {
        ResourceRef::new(GROUP, VERSION, self.plural(), self.kind())
    }
}

/// The provider of an external credential: `GitHub` or `Google` for their issuers, else the
/// issuer.
fn provider(external: &ExternalId) -> String {
    match external.issuer.as_str() {
        "https://github.com" => "GitHub".to_owned(),
        "https://accounts.google.com" => "Google".to_owned(),
        issuer => issuer.to_owned(),
    }
}

/// The name and creation time of any Kubernetes object.
pub(crate) trait Named {
    fn name(&self) -> &str;
    fn created(&self) -> Option<Timestamp>;
}

impl<K: Resource> Named for K {
    fn name(&self) -> &str {
        self.meta().name.as_deref().unwrap_or_default()
    }

    fn created(&self) -> Option<Timestamp> {
        self.meta().creation_timestamp.as_ref().map(|t| t.0)
    }
}

/// Whether the credential is a passkey.
pub(crate) const fn is_passkey(credential: &Credential) -> bool {
    matches!(credential.spec.kind, CredentialKind::Passkey(_))
}

/// What Zeabur Identity holds about its people, as far as the person may read it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Directory {
    pub(crate) users: Vec<User>,
    pub(crate) credentials: Vec<Credential>,
    pub(crate) invitations: Vec<Invitation>,
    pub(crate) grants: Vec<Grant>,
    /// Why the invitations were not read.
    pub(crate) invitations_error: Option<Status>,
    pub(crate) errors: Vec<Status>,
    /// Each member's projects, by user name; `None` when the bindings were not read.
    pub(crate) projects: Option<std::collections::BTreeMap<String, Vec<ProjectGrant>>>,
}

/// The objects of a kind that decode, and those that do not with why. One object of a shape
/// Zeabur does not know must not hide everyone else, nor be left out unsaid.
pub(crate) struct Decoded<O> {
    pub(crate) objects: Vec<O>,
    pub(crate) undecoded: Vec<Status>,
}

#[expect(
    clippy::disallowed_types,
    reason = "the cluster port answers objects of any kind"
)]
fn decode<O: Resource + DeserializeOwned>(
    objects: Vec<DynamicObject>,
    kind: IdentityKind,
) -> Decoded<O> {
    let mut decoded = Decoded {
        objects: Vec::new(),
        undecoded: Vec::new(),
    };
    for object in objects {
        let name = object.metadata.name.clone().unwrap_or_default();
        match object.try_parse::<O>() {
            Ok(object) => decoded.objects.push(object),
            Err(error) => decoded.undecoded.push(Status::invalid_field(
                API_VERSION,
                kind.kind(),
                &name,
                "",
                &error,
            )),
        }
    }
    decoded
}

/// What reading one kind gave: its objects, nothing because the API is not installed, or a
/// refusal.
pub(crate) enum Read<O> {
    Objects(Decoded<O>),
    NotInstalled,
}

pub(crate) async fn read<O: Resource + DeserializeOwned>(
    cluster: &dyn Cluster,
    namespace: &str,
    kind: IdentityKind,
) -> Result<Read<O>, ClusterError> {
    Ok(cluster
        .list_objects(&kind.resource(), Some(namespace))
        .await?
        .map_or(Read::NotInstalled, |objects| {
            Read::Objects(decode(objects, kind))
        }))
}

/// The problem for a refused or failed read of `kind`.
pub(crate) fn read_error(error: ClusterError, namespace: &str, kind: IdentityKind) -> ApiError {
    read_problem(
        error,
        &format!("Zeabur Identity's {} in {namespace}", kind.plural()),
        list_read(GROUP, kind.plural(), Some(namespace)),
    )
}

/// The objects of a kind that only adds to the answer, and why it could not be read.
fn optional<O>(
    read: Result<Read<O>, ClusterError>,
    namespace: &str,
    kind: IdentityKind,
    undecoded: &mut Vec<Status>,
) -> (Vec<O>, Option<Status>) {
    match read {
        Ok(Read::Objects(decoded)) => {
            undecoded.extend(decoded.undecoded);
            (decoded.objects, None)
        }
        Ok(Read::NotInstalled) => (Vec::new(), None),
        Err(error) => {
            let request = kind.resource().listed_in(Some(namespace));
            (Vec::new(), Some(crate::views::unread(request, error)))
        }
    }
}

/// Whether the `User` that owns the object of `metadata` is one of `users`. What a removed member
/// owned ends with them, also while the garbage collector has not deleted it yet.
fn owner_exists(metadata: &ObjectMeta, users: &[User]) -> bool {
    OwnerGraph::references(metadata)
        .iter()
        .filter(|owner| owner.kind == IdentityKind::User.kind())
        .all(|owner| {
            users
                .iter()
                .any(|user| user.metadata.uid.as_ref() == Some(&owner.uid))
        })
}

impl Directory {
    /// Reads users and credentials, which every answer needs (a refusal is the answer), and
    /// invitations and grants, which only add to it.
    /// `None`: Zeabur Identity is not installed.
    pub(crate) async fn load(
        cluster: &dyn Cluster,
        namespace: &str,
    ) -> Result<Option<Self>, (IdentityKind, ClusterError)> {
        let (users, credentials, invitations, grants) = futures_util::join!(
            read::<User>(cluster, namespace, IdentityKind::User),
            read::<Credential>(cluster, namespace, IdentityKind::Credential),
            read::<Invitation>(cluster, namespace, IdentityKind::Invitation),
            read::<Grant>(cluster, namespace, IdentityKind::Grant),
        );
        let Read::Objects(users) = users.map_err(|e| (IdentityKind::User, e))? else {
            return Ok(None);
        };
        let mut undecoded = users.undecoded;
        // Without them nobody would seem to have a way to sign in.
        let Read::Objects(credentials) = credentials.map_err(|e| (IdentityKind::Credential, e))?
        else {
            return Ok(None);
        };
        undecoded.extend(credentials.undecoded);
        let mut credentials = credentials.objects;
        let (mut invitations, invitations_error) = optional(
            invitations,
            namespace,
            IdentityKind::Invitation,
            &mut undecoded,
        );
        let (mut grants, grants_error) =
            optional(grants, namespace, IdentityKind::Grant, &mut undecoded);
        credentials.retain(|c| owner_exists(&c.metadata, &users.objects));
        invitations.retain(|i| owner_exists(&i.metadata, &users.objects));
        grants.retain(|g| owner_exists(&g.metadata, &users.objects));
        Ok(Some(Self {
            users: users.objects,
            credentials,
            invitations,
            grants,
            invitations_error,
            errors: grants_error.into_iter().chain(undecoded).collect(),
            projects: None,
        }))
    }

    pub(crate) fn user(&self, username: &str) -> Option<&User> {
        self.users.iter().find(|u| u.name() == username)
    }

    /// Whether `username` has a passkey, a password or a linked account. A `Credential` that is
    /// not understood could be theirs, so it counts.
    pub(crate) fn can_sign_in(&self, username: &str) -> bool {
        self.credentials.iter().any(|c| c.spec.user == username)
            || self.errors.iter().any(|error| {
                error
                    .details
                    .as_ref()
                    .is_some_and(|d| d.kind == IdentityKind::Credential.kind())
            })
    }

    /// Refuses when a link, a way to sign in or a session was not read: it could be `username`'s,
    /// and what removes all of them would leave it.
    ///
    /// # Errors
    ///
    /// The first read that failed, or the first object that does not decode.
    pub(crate) fn all_read(&self, namespace: &str, username: &str) -> Result<(), ApiError> {
        let unread = self
            .invitations_error
            .iter()
            .map(|error| (IdentityKind::Invitation, error))
            .chain(self.errors.iter().map(|error| (IdentityKind::Grant, error)))
            .find(|(_, error)| {
                let details = error.details.as_ref();
                details.is_none_or(|d| d.kind != IdentityKind::User.kind())
            });
        let Some((kind, error)) = unread else {
            return Ok(());
        };
        let ApiError(mut problem) =
            read_error(ClusterError::Status(error.clone()), namespace, kind);
        problem.summary = Message::new("members.notAllRead").with("name", username);
        Err(ApiError::from(*problem))
    }

    /// The person's passkeys: what the last-passkey rule counts.
    pub(crate) fn passkeys_of(&self, username: &str) -> usize {
        self.credentials
            .iter()
            .filter(|c| c.spec.user == username && is_passkey(c))
            .count()
    }

    /// The member `user`, as `you` (the person's Kubernetes user name) sees them, with their
    /// projects when the bindings could be read. `project_roles` says whether Zeabur Identity
    /// gives roles per project.
    pub(crate) fn member(
        &self,
        user: &User,
        namespace: &str,
        you: Option<&str>,
        projects: Option<Vec<ProjectGrant>>,
        project_roles: bool,
    ) -> MemberView {
        let username = user.name().to_owned();
        let is_you = you.is_some_and(|you| you == format!("{USER_PREFIX}{username}"));
        let mine = |owner: &str| owner == username;
        let mut passkeys = Vec::new();
        let mut linked = Vec::new();
        let mut password = None;
        for credential in self.credentials.iter().filter(|c| mine(&c.spec.user)) {
            let origin = ObjectReference::complete(
                API_VERSION,
                "Credential",
                Some(namespace),
                credential.name(),
            );
            let status = credential.status.as_ref();
            let last_used_at = status
                .and_then(|s| s.last_used_at)
                .and_then(|secs| Timestamp::from_second(secs).ok());
            match &credential.spec.kind {
                CredentialKind::Passkey(passkey) => {
                    let label = status
                        .and_then(|s| s.label.as_deref())
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .map(str::to_owned)
                        .or_else(|| passkey.label.clone().filter(|l| !l.trim().is_empty()));
                    passkeys.push(PasskeyView {
                        id: credential.name().to_owned(),
                        label,
                        created_at: credential.created(),
                        last_used_at,
                        synced: passkey.backup_eligible,
                        authenticator: passkey.aaguid.clone(),
                        origin,
                    });
                }
                CredentialKind::External(external) => {
                    linked.push(LinkedAccountView {
                        id: credential.name().to_owned(),
                        provider: provider(external),
                        created_at: credential.created(),
                        last_used_at,
                        origin,
                    });
                }
                CredentialKind::Password(password_spec) => {
                    password = Some(PasswordView {
                        id: credential.name().to_owned(),
                        created_at: credential.created(),
                        last_used_at,
                        second_factor: password_spec.totp.is_some(),
                        origin,
                    });
                }
            }
        }
        passkeys.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
        let grants: Vec<_> = self.grants.iter().filter(|g| mine(&g.spec.user)).collect();
        let last_sign_in_at = grants
            .iter()
            .filter_map(|g| Timestamp::from_second(g.spec.auth_time).ok())
            .chain(passkeys.iter().filter_map(|p| p.last_used_at))
            .chain(linked.iter().filter_map(|l| l.last_used_at))
            .chain(password.as_ref().and_then(|p| p.last_used_at))
            .max();
        let spec = &user.spec;
        let admin = spec.account_type == AccountType::Admin;
        MemberView {
            id: format!("members/{username}"),
            display_name: spec.display_name.clone().filter(|n| !n.trim().is_empty()),
            groups: spec.groups.clone(),
            role: if admin {
                MemberRole::Admin
            } else {
                MemberRole::Member
            },
            actions: MemberActions {
                can_remove: !is_you,
                can_change_access: !is_you && (!project_roles || admin || projects.is_some()),
            },
            projects: projects.filter(|_| !admin),
            disabled: spec.disabled,
            passkeys,
            linked,
            password,
            last_sign_in_at,
            sessions: grants.len(),
            you: is_you,
            origin: ObjectReference::complete(API_VERSION, "User", Some(namespace), &username),
            username,
        }
    }

    pub(crate) fn invitation(
        &self,
        invitation: &Invitation,
        namespace: &str,
    ) -> Result<InvitationView, ApiError> {
        let username = &invitation.spec.user;
        let expires_at = Timestamp::from_second(invitation.spec.expires_at).map_err(|_range| {
            ApiError::from(Problem::new(
                Kind::Internal,
                format!(
                    "Zeabur Identity gave invitation {} an expiry out of range.",
                    invitation.name()
                ),
            ))
        })?;
        Ok(InvitationView {
            id: format!("members/invitations/{}", invitation.name()),
            name: invitation.name().to_owned(),
            username: username.clone(),
            expires_at,
            created_at: invitation.created(),
            new_member: self.user(username).is_none()
                || !self.credentials.iter().any(|c| &c.spec.user == username),
            origin: ObjectReference::complete(
                API_VERSION,
                "Invitation",
                Some(namespace),
                invitation.name(),
            ),
        })
    }

    /// Every member (sorted by name) and every invitation still valid at `now` (soonest to
    /// expire first).
    pub(crate) fn view(
        &self,
        namespace: &str,
        you: Option<&str>,
        now: Timestamp,
        shown: AlwaysShown,
    ) -> Result<MembersView, ApiError> {
        let mut items: Vec<MemberView> = self
            .users
            .iter()
            .map(|user| {
                let projects = self
                    .projects
                    .as_ref()
                    .map(|grants| grants.get(user.name()).cloned().unwrap_or_default());
                self.member(user, namespace, you, projects, shown.project_roles)
            })
            .collect();
        items.sort_by(|a, b| a.username.cmp(&b.username));
        let mut invitations = self
            .invitations
            .iter()
            .filter(|i| i.spec.expires_at > now.as_second())
            .map(|i| self.invitation(i, namespace))
            .collect::<Result<Vec<_>, _>>()?;
        invitations.sort_by(|a, b| a.expires_at.cmp(&b.expires_at).then(a.name.cmp(&b.name)));
        Ok(MembersView {
            installed: true,
            items: Listed::Items(items),
            invitations: self
                .invitations_error
                .clone()
                .map_or(Listed::Items(invitations), Listed::Error),
            errors: self.errors.clone(),
            ..shown.without_identity()
        })
    }
}

/// What the answer holds whether or not Zeabur Identity is installed.
#[derive(Debug, Clone)]
pub(crate) struct AlwaysShown {
    pub(crate) setup_links: SetupLinks,
    pub(crate) can_manage: AccessReview,
    /// API tokens are plain ServiceAccounts: they work without Zeabur Identity.
    pub(crate) api_tokens: Listed<super::tokens::ApiTokenView>,
    pub(crate) can_manage_tokens: AccessReview,
    pub(crate) project_roles: bool,
}

impl AlwaysShown {
    /// The answer when Zeabur Identity is not installed.
    pub(crate) fn without_identity(self) -> MembersView {
        MembersView {
            id: "members".to_owned(),
            installed: false,
            items: Listed::Items(Vec::new()),
            invitations: Listed::Items(Vec::new()),
            setup_links: self.setup_links,
            can_manage: self.can_manage,
            project_roles: self.project_roles,
            assignable_roles: super::access::ProjectRole::ALL.to_vec(),
            default_role: super::access::ProjectRole::DEFAULT,
            api_tokens: self.api_tokens,
            can_manage_tokens: self.can_manage_tokens,
            errors: Vec::new(),
        }
    }

    /// The answer when the members could not be read: `error` is why.
    pub(crate) fn without_members(self, error: Status) -> MembersView {
        MembersView {
            installed: true,
            items: Listed::Error(error.clone()),
            invitations: Listed::Error(error),
            ..self.without_identity()
        }
    }
}

/// Whether setup links can be made and redeemed here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetupLinks {
    /// The address links open at; `None` when neither the server's configuration nor the
    /// Identity Deployment (where it can be read) names it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issuer: Option<String>,
    /// Whether Zeabur Identity redeems invitations (`--invitations`), from its Deployment;
    /// `None` when it could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accepted: Option<bool>,
}

/// The issuer and whether invitations are redeemed, from the Identity Deployment's container:
/// `ZEABUR_IDENTITY_ISSUER`, and `--invitations` or `ZEABUR_IDENTITY_INVITATIONS`.
pub(crate) fn from_deployment(deployment: &Deployment) -> (Option<String>, Option<bool>) {
    let containers = deployment
        .spec
        .as_ref()
        .and_then(|spec| spec.template.spec.as_ref())
        .map(|pod| &pod.containers);
    let Some(containers) = containers else {
        return (None, None);
    };
    let mut issuer = None;
    let mut accepted = false;
    for container in containers {
        if container
            .args
            .iter()
            .flatten()
            .any(|a| a == "--invitations" || a == "--invitations=true")
        {
            accepted = true;
        }
        for env in container.env.iter().flatten() {
            match env.name.as_str() {
                "ZEABUR_IDENTITY_ISSUER" => issuer.clone_from(&env.value),
                "ZEABUR_IDENTITY_INVITATIONS" => {
                    accepted |= env
                        .value
                        .as_deref()
                        .is_some_and(|v| v.eq_ignore_ascii_case("true"));
                }
                _ => {}
            }
        }
    }
    (issuer, Some(accepted))
}

/// Where links lead and whether they work, from the settings and the Identity Deployment.
pub(crate) async fn setup_links(cluster: &dyn Cluster, settings: &IdentitySettings) -> SetupLinks {
    let deployments = ResourceRef::new("apps", "v1", "deployments", "Deployment");
    let found = cluster
        .get_object(&deployments, Some(&settings.namespace), DEPLOYMENT)
        .await
        .ok()
        .flatten()
        .and_then(|d| d.try_parse::<Deployment>().ok());
    let (issuer, accepted) = found.as_ref().map_or((None, None), from_deployment);
    SetupLinks {
        issuer: settings
            .issuer
            .clone()
            .or(issuer)
            .map(|i| i.trim_end_matches('/').to_owned()),
        accepted,
    }
}

/// Whether the person may create invitations: the right every change here starts with.
pub(crate) async fn can_manage(cluster: &dyn Cluster, namespace: &str) -> AccessReview {
    cluster
        .review_access(&request(
            "create",
            IdentityKind::Invitation,
            namespace,
            None,
        ))
        .await
        .into()
}

/// A request Zeabur makes to `kind`, as a refusal names it.
pub(crate) fn request(
    verb: &str,
    kind: IdentityKind,
    namespace: &str,
    name: Option<&str>,
) -> Denied {
    Denied::new(verb, GROUP, kind.plural(), Some(namespace), name)
}

/// A passkey: a way to sign in that lives on a device or in a password manager.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PasskeyView {
    /// The `Credential` object's name.
    pub id: String,
    /// The name its owner gave it, at enrolment or since.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// When it was added.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// When it last signed in, where Zeabur Identity records it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<Timestamp>,
    /// Whether it may be synced to the owner's other devices (the authenticator's BE flag).
    pub synced: bool,
    /// The authenticator model (AAGUID), when it reported one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authenticator: Option<String>,
    /// The `Credential`.
    pub origin: ObjectReference,
}

/// An account at an upstream provider, such as GitHub or Google, linked for everyday sign-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LinkedAccountView {
    /// The `Credential` object's name.
    pub id: String,
    /// `GitHub`, `Google`, or the upstream issuer of another provider.
    pub provider: String,
    /// When it was linked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// When it last signed in, where recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<Timestamp>,
    /// The `Credential`.
    pub origin: ObjectReference,
}

/// A password, with or without a second factor. A member has at most one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PasswordView {
    /// The `Credential` object's name.
    pub id: String,
    /// When it was set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// When it last signed in, where recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<Timestamp>,
    /// Whether sign-in asks for an authenticator code after the password.
    pub second_factor: bool,
    /// The `Credential`.
    pub origin: ObjectReference,
}

/// What a member may do in the cluster, as far as Zeabur Identity grants it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MemberRole {
    /// An admin account (`accountType: Admin`): full rights, passkey sign-in only.
    Admin,
    /// Signs in; their rights are whatever RBAC grants their name and groups.
    Member,
}

/// A person who can sign in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemberView {
    /// `members/<username>`.
    pub id: String,
    /// Login name; Kubernetes sees `zeabur:<username>`.
    pub username: String,
    /// Name shown in the interface.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// Groups; Kubernetes sees each as `zeabur:<group>`.
    pub groups: Vec<String>,
    /// Admin or member.
    pub role: MemberRole,
    /// A member's roles in projects, by project; `None` when Zeabur could not read them. An
    /// admin's are left out: their rights cover every project.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projects: Option<Vec<ProjectGrant>>,
    /// A disabled member cannot sign in.
    pub disabled: bool,
    /// Passkeys, oldest first.
    pub passkeys: Vec<PasskeyView>,
    /// Linked GitHub or Google accounts.
    pub linked: Vec<LinkedAccountView>,
    /// Their password, if they set one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<PasswordView>,
    /// The latest sign-in Zeabur Identity knows of: from stored grants and recorded last use.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_sign_in_at: Option<Timestamp>,
    /// Stored grants, including sessions that can no longer renew.
    pub sessions: usize,
    /// Whether this is the person asking.
    pub you: bool,
    /// What the person asking may do to this member.
    #[serde(flatten)]
    pub actions: MemberActions,
    /// The `User`.
    pub origin: ObjectReference,
}

/// What the person asking may do to a member.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemberActions {
    /// Remove them: never yourself.
    pub can_remove: bool,
    /// Change their access: never your own, and not when their project roles could not be read,
    /// since saving would replace roles nobody saw.
    pub can_change_access: bool,
}

/// A pending one-time setup link. Its token is not kept anywhere: it can be revoked, not shown
/// again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InvitationView {
    /// `members/invitations/<name>`.
    pub id: String,
    /// The `Invitation` object's name.
    pub name: String,
    /// Who it enrols a passkey for.
    pub username: String,
    /// When it stops working.
    pub expires_at: Timestamp,
    /// When it was made.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// Whether it is for someone who cannot sign in yet (no credential).
    pub new_member: bool,
    /// The `Invitation`.
    pub origin: ObjectReference,
}

/// Everyone who can sign in, and the links waiting to be used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MembersView {
    /// `members`.
    pub id: String,
    /// API tokens, by name: machine accounts with the access of a member.
    pub api_tokens: Listed<super::tokens::ApiTokenView>,
    /// Whether Zeabur Identity is installed; when not, everything else is empty.
    pub installed: bool,
    /// Members, by user name.
    pub items: Listed<MemberView>,
    /// Pending invitations, soonest to expire first.
    pub invitations: Listed<InvitationView>,
    /// Whether setup links can be made and redeemed.
    pub setup_links: SetupLinks,
    /// Whether the person may create invitations, as far as their rules tell.
    pub can_manage: AccessReview,
    /// Whether the person may create API tokens: `create serviceaccounts` in the token
    /// namespace.
    pub can_manage_tokens: AccessReview,
    /// Whether members can be given Developer or Viewer in chosen projects (the chart's member
    /// roles are installed).
    pub project_roles: bool,
    /// The roles a member can be given in a project, in the order to offer them.
    pub assignable_roles: Vec<super::access::ProjectRole>,
    /// The role a new member gets in a project unless another is chosen.
    pub default_role: super::access::ProjectRole,
    /// What could not be read besides the lists, which is left out of the members above: kinds the
    /// person may not read (grants, role bindings), and Zeabur Identity's objects whose shape
    /// Zeabur does not know.
    pub errors: Vec<Status>,
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use zeabur_identity_api::credential::{CredentialSpec, Password};

    use super::*;

    fn object<O: DeserializeOwned>(value: Value) -> O {
        serde_json::from_value(value).unwrap()
    }

    fn user(name: &str, admin: bool) -> User {
        object(json!({
            "metadata": {"name": name},
            "spec": {"username": name, "groups": [],
                     "accountType": if admin {"Admin"} else {"Regular"}}
        }))
    }

    fn passkey(name: &str, user: &str, created: &str, status: &Value) -> Credential {
        object(json!({
            "metadata": {"name": name, "creationTimestamp": created},
            "status": status,
            "spec": {"user": user,
                     "passkey": {"credentialId": "abc", "record": "{}", "label": "MacBook"}}
        }))
    }

    fn directory() -> Directory {
        Directory {
            users: vec![user("ada", true), user("bob", false)],
            credentials: vec![
                passkey("c-2", "ada", "2026-10-02T00:00:00Z", &json!({})),
                passkey(
                    "c-1",
                    "ada",
                    "2026-10-01T00:00:00Z",
                    &json!({"label": "Phone", "lastUsedAt": 1_792_483_200}),
                ),
                object(json!({
                    "metadata": {"name": "c-3", "creationTimestamp": "2026-10-03T00:00:00Z"},
                    "spec": {"user": "bob",
                             "external": {"issuer": "https://github.com", "subject": "1"}}
                })),
            ],
            invitations: vec![
                object(json!({"metadata": {"name": "inv-old"},
                    "spec": {"user": "bob", "tokenHash": format!("sha256:{}", "0".repeat(64)), "expiresAt": 100}})),
                object(json!({"metadata": {"name": "inv-new"},
                    "spec": {"user": "cy", "tokenHash": format!("sha256:{}", "0".repeat(64)), "expiresAt": 2_000_000_000}})),
            ],
            grants: vec![object(json!({"metadata": {"name": "g-1"},
                "spec": {"user": "ada", "client": "web", "audience": "zeabur", "authTime": 1_760_947_200,
                    "expiresAt": 2_000_000_000, "initialIdleExpiresAt": 2_000_000_000,
                    "initialHash": format!("sha256:{}", "0".repeat(64))},
                "status": {"currentHash": format!("sha256:{}", "1".repeat(64)),
                    "reauth": {"authTime": 1_760_947_300, "credential": "c-1",
                               "credentialVersion": "uid-c-1/1"}}}))],
            invitations_error: None,
            errors: Vec::new(),
            projects: None,
        }
    }

    fn shown() -> AlwaysShown {
        AlwaysShown {
            setup_links: SetupLinks {
                issuer: None,
                accepted: None,
            },
            can_manage: AccessReview::allowed(),
            api_tokens: Listed::Items(Vec::new()),
            can_manage_tokens: AccessReview::allowed(),
            project_roles: true,
        }
    }

    #[test]
    fn a_member_has_their_passkeys_oldest_first_with_the_name_chosen_last() {
        let view = directory()
            .view(
                "zeabur-identity",
                Some("zeabur:ada"),
                Timestamp::from_second(1_000_000_000).unwrap(),
                shown(),
            )
            .unwrap();
        let ada = &view.items.items().unwrap()[0];
        assert_eq!(ada.username, "ada");
        assert!(ada.you);
        assert_eq!(ada.role, MemberRole::Admin);
        let labels: Vec<_> = ada.passkeys.iter().map(|p| p.label.as_deref()).collect();
        assert_eq!(labels, [Some("Phone"), Some("MacBook")]);
        assert_eq!(ada.sessions, 1);
        // The recorded use is later than the grant's sign-in.
        assert_eq!(
            ada.last_sign_in_at,
            Some("2026-10-20T08:00:00Z".parse().unwrap())
        );
        let bob = &view.items.items().unwrap()[1];
        assert!(!bob.you);
        assert_eq!(bob.role, MemberRole::Member);
        assert_eq!(bob.passkeys.len(), 0);
        assert_eq!(bob.linked[0].provider, "GitHub");
        assert_eq!(bob.last_sign_in_at, None);
        assert!(!ada.actions.can_remove && !ada.actions.can_change_access);
        // Bob's project roles were not read: saving his access would replace roles nobody saw.
        assert!(bob.actions.can_remove && !bob.actions.can_change_access);
    }

    #[test]
    fn expired_invitations_are_left_out_and_one_for_a_new_name_is_a_new_member() {
        let view = directory()
            .view(
                "zeabur-identity",
                None,
                Timestamp::from_second(1_000_000_000).unwrap(),
                shown(),
            )
            .unwrap();
        let invitations = view.invitations.items().unwrap();
        assert_eq!(invitations.len(), 1);
        assert_eq!(invitations[0].username, "cy");
        assert!(invitations[0].new_member);
    }

    #[test]
    fn an_invitation_expiry_out_of_range_is_refused_not_dated() {
        let mut directory = directory();
        directory
            .invitations
            .push(object(json!({"metadata": {"name": "inv-far"},
            "spec": {"user": "dee", "tokenHash": format!("sha256:{}", "0".repeat(64)), "expiresAt": i64::MAX}})));
        let refused = directory.view(
            "zeabur-identity",
            None,
            Timestamp::from_second(1_000_000_000).unwrap(),
            shown(),
        );
        assert!(refused.is_err());
    }

    #[test]
    fn a_member_with_only_a_password_has_it_with_its_second_factor_and_last_use() {
        let mut directory = directory();
        directory.users.push(user("cy", false));
        directory.credentials.push(object(json!({
            "metadata": {"name": "password-cy", "generation": 2,
                         "creationTimestamp": "2026-10-04T00:00:00Z"},
            "status": {"observedGeneration": 2, "lastUsedAt": 1_792_483_200},
            "spec": {"user": "cy", "password": {"hash": "$p$i=1$s$h",
                     "totp": {"secret": "sealed", "recovery": [], "enrolledStep": 1}}}
        })));
        let view = directory
            .view(
                "zeabur-identity",
                None,
                Timestamp::from_second(1_000_000_000).unwrap(),
                shown(),
            )
            .unwrap();
        let cy = view
            .items
            .items()
            .unwrap()
            .iter()
            .find(|m| m.username == "cy")
            .unwrap();
        let password = cy.password.as_ref().unwrap();
        assert!(password.second_factor);
        assert!(cy.passkeys.is_empty() && cy.linked.is_empty());
        assert_eq!(
            cy.last_sign_in_at,
            Some("2026-10-20T08:00:00Z".parse().unwrap())
        );
        // Ada and Bob have no password.
        assert!(
            view.items
                .items()
                .unwrap()
                .iter()
                .filter(|m| m.username != "cy")
                .all(|m| m.password.is_none())
        );
    }

    #[test]
    fn a_password_without_a_second_factor_says_so() {
        let spec: CredentialSpec =
            object(json!({"user": "cy", "password": {"hash": "$p$i=1$s$h"}}));
        assert!(matches!(
            spec.kind,
            CredentialKind::Password(Password { totp: None, .. })
        ));
    }

    #[test]
    fn only_passkeys_count_towards_the_last_one() {
        let directory = directory();
        assert_eq!(directory.passkeys_of("ada"), 2);
        assert_eq!(directory.passkeys_of("bob"), 0);
        assert_eq!(directory.passkeys_of("nobody"), 0);
    }

    #[test]
    fn the_deployment_names_the_issuer_and_whether_it_redeems_invitations() {
        let deployment = |args: Value, env: Value| -> Deployment {
            object(json!({"spec": {"selector": {}, "template": {"spec": {
                "containers": [{"name": "identity", "args": args, "env": env}]}}}}))
        };
        let issuer = json!([{"name": "ZEABUR_IDENTITY_ISSUER", "value": "https://id.example.com"}]);
        assert_eq!(
            from_deployment(&deployment(json!(["--invitations"]), issuer.clone())),
            (Some("https://id.example.com".to_owned()), Some(true))
        );
        assert_eq!(
            from_deployment(&deployment(json!([]), issuer)),
            (Some("https://id.example.com".to_owned()), Some(false))
        );
        assert_eq!(
            from_deployment(&deployment(
                Value::Null,
                json!([{"name": "ZEABUR_IDENTITY_INVITATIONS", "value": "true"}])
            )),
            (None, Some(true))
        );
        assert_eq!(from_deployment(&Deployment::default()), (None, None));
    }

    #[test]
    fn a_credential_of_a_shape_zeabur_does_not_know_is_named_with_why() {
        let objects: Vec<DynamicObject> = object(json!([
            {"apiVersion": API_VERSION, "kind": "Credential",
             "metadata": {"name": "c-1"},
             "spec": {"user": "ada", "passkey": {"credentialId": "abc", "record": "{}"}}},
            {"apiVersion": API_VERSION, "kind": "Credential",
             "metadata": {"name": "c-2"},
             "spec": {"user": "ada", "securityKey": {"credentialId": "abc"}}},
        ]));
        let decoded = decode::<Credential>(objects, IdentityKind::Credential);
        let names: Vec<_> = decoded.objects.iter().map(Named::name).collect();
        assert_eq!(names, ["c-1"]);
        let [undecoded] = decoded.undecoded.as_slice() else {
            panic!("one undecoded object, got {:?}", decoded.undecoded);
        };
        assert_eq!(
            (undecoded.code, undecoded.reason.as_str()),
            (422, "Invalid")
        );
        let details = undecoded.details.as_ref().unwrap();
        assert_eq!(
            (details.kind.as_str(), details.name.as_str()),
            ("Credential", "c-2")
        );
        let [cause] = undecoded.causes() else {
            panic!("one cause, got {undecoded:?}");
        };
        assert_eq!(
            (cause.reason.as_str(), cause.field.as_str()),
            (zeabur_model::status::FIELD_VALUE_INVALID, "")
        );
        assert!(cause.message.contains("CredentialKind"), "{undecoded:?}");
    }
}
