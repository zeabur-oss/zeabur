//! `/api/v1/members`: everyone who can sign in, invitations, setup links and removals.

use axum::extract::State;
use axum::http::StatusCode;
use zeabur_core::message::Message;
use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_identity_api::credential::Credential;
use zeabur_kube::{Cluster, Preconditions, WriteBody, WriteRequest};
use zeabur_model::Listed;

use super::directory::{
    AlwaysShown, Directory, IdentityKind, MembersView, Named, SetupLinks, can_manage, is_passkey,
    read_error, request, setup_links,
};
use super::writes::{
    INVITE_SECONDS, RESET_SECONDS, SetupLinkRequest, SetupLinkView, clear, delete, issue, refuse,
    target, user_object,
};
use super::{USER_PREFIX, access, tokens};
use crate::error::{ApiError, Problems, list_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::views::unread;

/// The problem when Zeabur Identity is not installed.
pub(crate) fn not_installed(namespace: &str) -> ApiError {
    let mut problem = Problem::new(
        Kind::NotFound,
        format!("Zeabur Identity is not installed in this cluster (no users in {namespace})."),
    );
    problem.summary = Message::new("members.notInstalled");
    problem.fix_for_occasion(
        "Install Zeabur Identity, or start Zeabur with the namespace it runs in.",
        Message::new("members.notInstalled.fix"),
    );
    ApiError::from(problem)
}

/// The issuer setup links start with, or the problem that says why there is none.
pub(crate) fn issuer_of(links: &SetupLinks) -> Result<String, ApiError> {
    links.issuer.clone().ok_or_else(|| {
        refuse(
            "Zeabur does not know Zeabur Identity's address, so it cannot make a link.",
            "Start Zeabur with --issuer-url, or let it read the zeabur-identity Deployment.",
            "members.noIssuer",
        )
    })
}

/// Who the person is to Kubernetes, for a check that needs to know.
async fn known_you(cluster: &dyn Cluster) -> Result<String, ApiError> {
    cluster
        .whoami()
        .await
        .map(|i| i.username)
        .map_err(|e| ApiError::from(e.into_problem("your identity")))
}

/// Who the person is to Kubernetes, to show; empty when the cluster will not say.
pub(crate) async fn you(cluster: &dyn Cluster) -> String {
    cluster.whoami().await.map_or_default(|i| i.username)
}

/// The directory, or the problem when Zeabur Identity is not installed.
pub(crate) async fn directory(
    cluster: &dyn Cluster,
    namespace: &str,
) -> Result<Directory, ApiError> {
    Directory::load(cluster, namespace)
        .await
        .map_err(|(kind, error)| read_error(error, namespace, kind))?
        .ok_or_else(|| not_installed(namespace))
}

fn no_member(username: &str) -> ApiError {
    ApiError::from(Problem::new(
        Kind::NotFound,
        format!("There is no member {username}."),
    ))
}

/// The reads of `GET /members` that decide whether the page opens: any of Identity's kinds, or
/// the bindings and ServiceAccounts that API tokens are, which work without Zeabur Identity.
fn reads(namespace: &str) -> Vec<Denied> {
    use super::directory::IdentityKind;
    [
        IdentityKind::User,
        IdentityKind::Credential,
        IdentityKind::Invitation,
        IdentityKind::Grant,
    ]
    .map(|kind| list_read(super::GROUP, kind.plural(), Some(namespace)))
    .into_iter()
    .chain([access::request(), tokens::read()])
    .collect()
}

/// Whether the person may open Members: see [`crate::head`].
#[utoipa::path(head, path = "/api/v1/members", tag = "members", operation_id = "checkMembers", responses((status = 200, description = "The person may open the page."), (status = 403, description = "None of its reads is allowed."), (status = 503, description = "Whether it is allowed could not be checked.")))]
pub(crate) async fn head(State(state): State<AppState>, Person(cluster): Person) -> StatusCode {
    crate::head::status(cluster.as_ref(), &reads(&state.settings.identity.namespace)).await
}

/// Everyone who can sign in, and the setup links waiting to be used.
#[utoipa::path(get, path = "/api/v1/members", tag = "members", operation_id = "listMembers",
    responses((status = 200, body = MembersView),
              Problems<401>,
              Problems<403>))]
pub(crate) async fn list(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<MembersView>, ApiError> {
    let identity = &state.settings.identity;
    let namespace = identity.namespace.as_str();
    crate::head::require(cluster.as_ref(), &reads(namespace), "the members").await?;
    let (directory, you, links, can, can_tokens, bindings) = futures_util::join!(
        Directory::load(cluster.as_ref(), namespace),
        you(cluster.as_ref()),
        setup_links(cluster.as_ref(), identity),
        can_manage(cluster.as_ref(), namespace),
        tokens::can_manage(cluster.as_ref()),
        access::read(cluster.as_ref()),
    );
    // A token's projects come from the bindings, so without them there is no list to show.
    let (projects, api_tokens, refused) = match bindings {
        Ok(bindings) => {
            let bindings = bindings.unwrap_or_default();
            let listed = tokens::list(cluster.as_ref(), &bindings).await;
            (
                Some(access::grants_by_member(&bindings)),
                Listed::from(listed.map_err(|e| unread(tokens::read(), e))),
                None,
            )
        }
        Err(error) => {
            let error = unread(access::request(), error);
            (None, Listed::Error(error.clone()), Some(error))
        }
    };
    let shown = AlwaysShown {
        setup_links: links,
        can_manage: can,
        api_tokens,
        can_manage_tokens: can_tokens,
        project_roles: identity.project_roles,
    };
    let mut directory = match directory {
        Ok(Some(directory)) => directory,
        Ok(None) => {
            let mut view = shown.without_identity();
            view.errors.extend(refused);
            return Ok(Json(view));
        }
        // API tokens are read apart from the members, so they are still in the answer.
        Err((kind, error)) => {
            let request = list_read(super::GROUP, kind.plural(), Some(namespace));
            return Ok(Json(shown.without_members(unread(request, error))));
        }
    };
    directory.projects = projects;
    directory.errors.extend(refused);
    directory
        .view(namespace, Some(&you), (state.clock)(), shown)
        .map(Json)
}

/// Revokes a setup link that has not been used. One already used or expired is gone already.
#[utoipa::path(delete, path = "/api/v1/members/invitations/{name}", tag = "members",
    operation_id = "revokeInvitation",
    params(("name" = String, Path, description = "The `Invitation` object's name")),
    responses((status = 204),
              Problems<403>))]
pub(crate) async fn revoke_invitation(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
    let namespace = state.settings.identity.namespace.as_str();
    let write = WriteRequest {
        target: target(IdentityKind::Invitation, namespace, &name),
        body: WriteBody::Delete(Preconditions::default()),
        dry_run: false,
    };
    match cluster.write(&write).await {
        Ok(_) => Ok(StatusCode::NO_CONTENT),
        Err(error) if error.code() == Some(404) => Ok(StatusCode::NO_CONTENT),
        Err(error) => Err(read_problem(
            error,
            &format!("Invitation {name}"),
            request("delete", IdentityKind::Invitation, namespace, Some(&name)),
        )),
    }
}

/// A new setup link for a member: to add a passkey, or (`reset`) to start over after a lost one.
/// It lasts 7 days for someone who has no way to sign in yet, and 24 hours for anyone else.
#[utoipa::path(post, path = "/api/v1/members/{username}/setup-links", tag = "members",
    operation_id = "createSetupLink", request_body = SetupLinkRequest,
    params(("username" = String, Path, description = "The member's user name")),
    responses((status = 201, body = SetupLinkView),
              Problems<403>,
              Problems<404>,
              Problems<409>))]
pub(crate) async fn setup_link(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(username): Path<String>,
    Json(link): Json<SetupLinkRequest>,
) -> Result<(StatusCode, Json<SetupLinkView>), ApiError> {
    let identity = &state.settings.identity;
    let namespace = identity.namespace.as_str();
    let issuer = issuer_of(&setup_links(cluster.as_ref(), identity).await)?;
    let directory = directory(cluster.as_ref(), namespace).await?;
    let Some(user) = user_object(cluster.as_ref(), namespace, &username).await? else {
        return Err(no_member(&username));
    };
    // Before a reset removes the ways to sign in.
    let seconds = if directory.can_sign_in(&username) {
        RESET_SECONDS
    } else {
        INVITE_SECONDS
    };
    if link.reset {
        if known_you(cluster.as_ref()).await? == format!("{USER_PREFIX}{username}") {
            return Err(refuse(
                "You cannot reset your own account: it would remove the passkey you are using.",
                "Add a passkey from your account instead, or ask another admin.",
                "members.resetSelf",
            ));
        }
        directory.all_read(namespace, &username)?;
    }
    let now = (state.clock)();
    let namespace = namespace.to_owned();
    let member = username.clone();
    let (url, name, expires_at) = zeabur_apply::to_end(async move {
        let cluster = cluster.as_ref();
        if link.reset {
            clear(cluster, &namespace, &directory, &member).await?;
        }
        issue(cluster, &namespace, &issuer, &user, now, seconds).await
    })
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(SetupLinkView::new(
            url, username, expires_at, name, false, link.reset,
        )),
    ))
}

/// The rule for removing a credential of `username` as `you`: never your own last passkey.
pub(crate) fn check_removal(
    directory: &Directory,
    credential: &Credential,
    you: &str,
) -> Result<(), ApiError> {
    let owner = &credential.spec.user;
    let own = you == format!("{USER_PREFIX}{owner}");
    if own && is_passkey(credential) && directory.passkeys_of(owner) <= 1 {
        return Err(refuse(
            "This is your only passkey, so removing it could lock you out.",
            "Add another passkey first, then remove this one.",
            "account.lastPasskey",
        ));
    }
    Ok(())
}

/// Finds `username`'s credential `id`.
pub(crate) fn credential<'a>(
    directory: &'a Directory,
    username: &str,
    id: &str,
) -> Result<&'a Credential, ApiError> {
    directory
        .credentials
        .iter()
        .find(|c| c.name() == id && c.spec.user == username)
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!("{username} has no passkey or linked account {id}."),
            ))
        })
}

/// Removes a member's passkey or linked account. Sessions last authenticated with it end at
/// once. Issued access tokens work until expiry. Your own last passkey is refused.
#[utoipa::path(delete, path = "/api/v1/members/{username}/credentials/{id}", tag = "members",
    operation_id = "removeMemberCredential",
    params(("username" = String, Path, description = "The member's user name"),
           ("id" = String, Path, description = "The `Credential` object's name")),
    responses((status = 204),
              Problems<403>,
              Problems<404>,
              Problems<409>))]
pub(crate) async fn remove_passkey(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((username, id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let namespace = state.settings.identity.namespace.as_str();
    let (directory, me) = futures_util::join!(
        directory(cluster.as_ref(), namespace),
        known_you(cluster.as_ref())
    );
    let (directory, me) = (directory?, me?);
    let found = credential(&directory, &username, &id)?;
    check_removal(&directory, found, &me)?;
    delete(cluster.as_ref(), IdentityKind::Credential, namespace, found).await?;
    Ok(StatusCode::NO_CONTENT)
}

impl SetupLinkView {
    pub(crate) const fn new(
        url: String,
        username: String,
        expires_at: zeabur_kube::k8s_openapi::jiff::Timestamp,
        name: String,
        created_member: bool,
        reset: bool,
    ) -> Self {
        Self {
            url,
            username,
            expires_at,
            name,
            created_member,
            reset,
        }
    }
}
