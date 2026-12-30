//! Changing Zeabur Identity's people: setup links and removals.

use std::collections::BTreeMap;
use std::fmt::Debug;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use json_patch::PatchOperation;
use kube::Resource;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use zeabur_core::crypto::random;
use zeabur_core::message::Message;
use zeabur_core::problem::{Kind, Problem};
use zeabur_identity_api::credential::Credential;
use zeabur_identity_api::grant::Grant;
use zeabur_identity_api::invitation::{Invitation, InvitationSpec};
use zeabur_identity_api::user::{AccountType, User, UserSpec};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference};
use zeabur_kube::k8s_openapi::jiff::{SignedDuration, Timestamp};
use zeabur_kube::{Cluster, ObjectTarget, Preconditions, WriteBody, WriteRequest};
use zeabur_plan::json::{add, test};

use super::directory::{IdentityKind, Named, Read, read, read_error, request};
use super::{API_VERSION, EXPIRES_AT_ANNOTATION, EXPIRY_BUCKET_LABEL, USER_LABEL};
use crate::error::{ApiError, read_problem, to_json};

/// How long a link lasts for someone who has no way to sign in yet, as
/// `zeabur-identityctl invite`'s default.
pub(crate) const INVITE_SECONDS: i64 = 7 * 24 * 3600;
/// How long a link lasts for someone who can sign in, or could until the reset that made it:
/// long enough to reach them, short enough to matter little if it leaks.
pub(crate) const RESET_SECONDS: i64 = 24 * 3600;

/// A member's setup link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetupLinkRequest {
    /// Also remove their passkeys, linked accounts, sessions and other links first, so only
    /// whoever opens this link gets in.
    #[serde(default)]
    pub reset: bool,
}

/// A one-time setup link, shown once: only its hash is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetupLinkView {
    /// The link; whoever opens it first adds a passkey to the account.
    pub url: String,
    /// Whose account it adds a passkey to.
    pub username: String,
    /// When it stops working.
    pub expires_at: Timestamp,
    /// The `Invitation` object's name, to revoke it.
    pub name: String,
    /// Whether the member was created now.
    pub created_member: bool,
    /// Whether their passkeys, sessions and other links were removed first.
    pub reset: bool,
}

/// Whether `name` can be a Zeabur Identity user name: a lower-case DNS subdomain of at most 63
/// characters, as its `User` schema requires.
#[must_use]
pub(crate) fn is_username(name: &str) -> bool {
    name.len() <= zeabur_model::kernel::dns::LABEL_MAX && zeabur_core::dns::is_dns_subdomain(name)
}

pub(crate) fn bad(detail: impl Into<String>) -> ApiError {
    ApiError::from(Problem::new(Kind::BadRequest, detail))
}

/// A change Zeabur refuses itself: the summary is the sentence `key` and the fix `key.fix`, so the
/// interface words both.
pub(crate) fn refuse(detail: &str, fix: &str, key: &str) -> ApiError {
    let mut problem = Problem::new(Kind::Conflict, detail);
    problem.summary = Message::new(key);
    problem.fix_for_occasion(fix, Message::new(&format!("{key}.fix")));
    ApiError::from(problem)
}

pub(crate) fn target(kind: IdentityKind, namespace: &str, name: &str) -> ObjectTarget {
    kind.resource().target(namespace, name)
}

async fn send(
    cluster: &dyn Cluster,
    kind: IdentityKind,
    namespace: &str,
    name: &str,
    body: WriteBody,
) -> Result<(), ApiError> {
    let verb = match &body {
        WriteBody::Create(_) | WriteBody::CreateAs { .. } => "create",
        WriteBody::Delete(_) => "delete",
        WriteBody::JsonPatch(_)
        | WriteBody::MergePatch(_)
        | WriteBody::Apply(_)
        | WriteBody::ApplyAs { .. }
        | WriteBody::EphemeralContainers(_) => "patch",
    };
    let write = WriteRequest {
        target: target(kind, namespace, name),
        body,
        dry_run: false,
    };
    cluster.write(&write).await.map(|_| ()).map_err(|error| {
        let what = format!("{} {name} in {namespace}", kind.kind());
        let named = (verb != "create").then_some(name);
        read_problem(error, &what, request(verb, kind, namespace, named))
    })
}

/// Deletes one object that is still the one read (its `uid`); one already gone is fine.
pub(crate) async fn delete<K: Resource + Sync>(
    cluster: &dyn Cluster,
    kind: IdentityKind,
    namespace: &str,
    object: &K,
) -> Result<(), ApiError> {
    let body = WriteBody::Delete(Preconditions {
        uid: object.meta().uid.clone(),
        resource_version: None,
        ..Preconditions::default()
    });
    match send(cluster, kind, namespace, object.name(), body).await {
        Err(error) if error.0.kind == Kind::NotFound => Ok(()),
        other => other,
    }
}

/// Deletes `username`'s invitations, then credentials, then grants. Each kind is read once the one
/// before it is gone: an invitation can add a passkey until it is deleted, and a passkey can start
/// a session.
pub(crate) async fn clear(
    cluster: &dyn Cluster,
    namespace: &str,
    username: &str,
) -> Result<(), ApiError> {
    use IdentityKind::{Credential as Key, Grant as Session, Invitation as Link};
    delete_all::<Invitation>(cluster, Link, namespace, |i| i.spec.user == username).await?;
    delete_all::<Credential>(cluster, Key, namespace, |c| c.spec.user == username).await?;
    delete_all::<Grant>(cluster, Session, namespace, |g| g.spec.user == username).await
}

/// Reads the objects of `kind` and deletes those that `chosen` picks.
///
/// # Errors
///
/// Also when an object does not decode, since it could be one of them.
async fn delete_all<K>(
    cluster: &dyn Cluster,
    kind: IdentityKind,
    namespace: &str,
    chosen: impl Fn(&K) -> bool,
) -> Result<(), ApiError>
where
    K: Resource + DeserializeOwned + Clone + Debug + Send + Sync,
{
    let failed = |error| read_error(error, namespace, kind);
    if let Read::Objects(all) = read::<K>(cluster, namespace, kind).await.map_err(failed)? {
        for object in all.objects.iter().filter(|object| chosen(object)) {
            delete(cluster, kind, namespace, object).await?;
        }
        if let Some(error) = all.undecoded.into_iter().next() {
            return Err(failed(zeabur_kube::ClusterError::Status(error)));
        }
    }
    Ok(())
}

pub(crate) fn managed() -> BTreeMap<String, String> {
    BTreeMap::from([(
        "app.kubernetes.io/managed-by".to_owned(),
        "zeabur".to_owned(),
    )])
}

/// The `User` for a new member.
pub(crate) fn new_user(
    namespace: &str,
    username: &str,
    display_name: Option<&str>,
    admin: bool,
) -> User {
    let mut user = User::new(
        username,
        UserSpec {
            username: username.to_owned(),
            account_type: account_type(admin),
            display_name: display_name
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(|n| n.chars().take(128).collect()),
            ..UserSpec::default()
        },
    );
    user.metadata.namespace = Some(namespace.to_owned());
    user.metadata.labels = Some(managed());
    user
}

const fn account_type(admin: bool) -> AccountType {
    if admin {
        AccountType::Admin
    } else {
        AccountType::Regular
    }
}

/// The JSON Patch that makes `user` an admin account or a regular one, against the object as
/// read; `None` when it already is what is asked.
pub(crate) fn admin_patch(user: &User, admin: bool) -> Option<Vec<PatchOperation>> {
    if (user.spec.account_type == AccountType::Admin) == admin {
        return None;
    }
    Some(vec![
        test("/metadata/uid", json!(user.metadata.uid)),
        test(
            "/metadata/resourceVersion",
            json!(user.metadata.resource_version),
        ),
        add("/spec/accountType", json!(account_type(admin))),
    ])
}

pub(crate) const fn is_test(operation: &PatchOperation) -> bool {
    matches!(operation, PatchOperation::Test(_))
}

/// A fresh token, `<name>.<secret>`.
fn token(name: &str) -> Result<String, ApiError> {
    let secret = random::<32>().map_err(|_random| {
        ApiError::from(Problem::new(
            Kind::Internal,
            "Zeabur could not make a random token.",
        ))
    })?;
    Ok(format!("{name}.{}", URL_SAFE_NO_PAD.encode(secret)))
}

/// The link that redeems `token`: the token in the fragment, which browsers send to no server.
#[must_use]
pub(crate) fn link(issuer: &str, token: &str) -> String {
    format!("{}/setup#token={token}", issuer.trim_end_matches('/'))
}

/// The `Invitation` object for `token`, owned by the `User` so it goes with them.
pub(crate) fn invitation(
    namespace: &str,
    name: &str,
    user: &ObjectMeta,
    token: &str,
    expires_at: i64,
) -> Invitation {
    let username = user.name.clone().unwrap_or_default();
    let mut labels = managed();
    labels.insert(USER_LABEL.to_owned(), username.clone());
    labels.insert(
        EXPIRY_BUCKET_LABEL.to_owned(),
        (expires_at / 3600).to_string(),
    );
    let mut invitation = Invitation::new(
        name,
        InvitationSpec {
            user: username.clone(),
            token_hash: zeabur_identity_api::token_hash(token.as_bytes()),
            expires_at,
        },
    );
    invitation.metadata = ObjectMeta {
        name: Some(name.to_owned()),
        namespace: Some(namespace.to_owned()),
        labels: Some(labels),
        annotations: Some(BTreeMap::from([(
            EXPIRES_AT_ANNOTATION.to_owned(),
            expires_at.to_string(),
        )])),
        owner_references: user.uid.clone().map(|uid| {
            vec![OwnerReference {
                api_version: API_VERSION.to_owned(),
                kind: "User".to_owned(),
                name: username,
                uid,
                ..OwnerReference::default()
            }]
        }),
        ..ObjectMeta::default()
    };
    invitation
}

/// An `Invitation` and the token whose hash it holds.
pub(crate) struct MadeInvitation {
    pub(crate) invitation: Invitation,
    pub(crate) token: String,
    pub(crate) expires_at: Timestamp,
}

/// A new invitation, with a random name and token, for the `User` `user` (its `uid` is the
/// owner's), lasting `seconds` from `now`.
pub(crate) fn made_invitation(
    namespace: &str,
    user: &ObjectMeta,
    now: Timestamp,
    seconds: i64,
) -> Result<MadeInvitation, ApiError> {
    let suffix = random::<8>().map_err(|_random| {
        ApiError::from(Problem::new(
            Kind::Internal,
            "Zeabur could not make a random name.",
        ))
    })?;
    let name = format!("inv-{}", hex::encode(suffix));
    let token = token(&name)?;
    let expires_at = now
        .checked_add(SignedDuration::from_secs(seconds))
        .map_err(|_overflow| {
            ApiError::from(Problem::new(
                Kind::Internal,
                "The link would expire past the last time Zeabur can represent.",
            ))
        })?;
    Ok(MadeInvitation {
        invitation: invitation(namespace, &name, user, &token, expires_at.as_second()),
        token,
        expires_at,
    })
}

/// Makes an invitation for the `User` `user` (as read, with its `uid`) lasting `seconds` from
/// `now`, and returns its link. Then it ends the member's other links ([`end_others`]).
pub(crate) async fn issue(
    cluster: &dyn Cluster,
    namespace: &str,
    issuer: &str,
    user: &User,
    now: Timestamp,
    seconds: i64,
) -> Result<(String, String, Timestamp), ApiError> {
    let made = made_invitation(namespace, &user.metadata, now, seconds)?;
    let name = made.invitation.name().to_owned();
    send(
        cluster,
        IdentityKind::Invitation,
        namespace,
        &name,
        WriteBody::Create(to_json(&made.invitation)?),
    )
    .await?;
    end_others(cluster, namespace, user.name(), &name).await?;
    Ok((link(issuer, &made.token), name, made.expires_at))
}

/// Deletes `username`'s invitations but the one named `kept`, so an older link stops working.
/// Every request calls this only after its own invitation exists, so of two made at once the later
/// sweep removes the other: never two links stay valid.
///
/// # Errors
///
/// A problem that says that an older link may still work.
pub(crate) async fn end_others(
    cluster: &dyn Cluster,
    namespace: &str,
    username: &str,
    kept: &str,
) -> Result<(), ApiError> {
    let older = |i: &Invitation| i.spec.user == username && i.name() != kept;
    delete_all(cluster, IdentityKind::Invitation, namespace, older)
        .await
        .map_err(|ApiError(cause)| {
            let mut problem = Problem::new(
                Kind::ClusterError,
                format!(
                    "The new link for {username} is made, but an older one may still work. {}",
                    cause.detail
                ),
            );
            problem.summary = Message::new("members.olderLink").with("name", username);
            problem.fix_for_occasion(
                "Create a new link: that ends the older ones.",
                Message::new("members.olderLink.fix"),
            );
            problem.kubernetes = cause.kubernetes;
            ApiError::from(problem)
        })
}

/// Reads `username`'s `User`; `None` when there is none.
pub(crate) async fn user_object(
    cluster: &dyn Cluster,
    namespace: &str,
    username: &str,
) -> Result<Option<User>, ApiError> {
    let resource = IdentityKind::User.resource();
    match cluster
        .get_object(&resource, Some(namespace), username)
        .await
    {
        Ok(found) => Ok(found.and_then(|o| o.try_parse().ok())),
        Err(error) if error.code() == Some(404) => Ok(None),
        Err(error) => Err(read_problem(
            error,
            &format!("User {username} in {namespace}"),
            request("get", IdentityKind::User, namespace, Some(username)),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_names_follow_the_user_schema() {
        for good in ["ada", "ada.lovelace", "a-1", "a", &"a".repeat(63)] {
            assert!(is_username(good), "{good}");
        }
        for bad in [
            "",
            "Ada",
            "ada_l",
            "-ada",
            "ada-",
            "ada..l",
            ".ada",
            "zeabur:ada",
            &"a".repeat(64),
        ] {
            assert!(!is_username(bad), "{bad}");
        }
    }

    #[test]
    fn a_link_carries_its_token_in_the_fragment_and_only_the_hash_is_stored() {
        let user = ObjectMeta {
            name: Some("ada".to_owned()),
            uid: Some("u-1".to_owned()),
            ..ObjectMeta::default()
        };
        let token = token("inv-1").unwrap();
        let (name, secret) = token.split_once('.').unwrap();
        assert_eq!(name, "inv-1");
        assert_eq!(secret.len(), 43);
        let object =
            serde_json::to_value(invitation("zeabur-identity", "inv-1", &user, &token, 7200))
                .unwrap();
        assert_eq!(object["spec"]["user"], "ada");
        assert_eq!(object["spec"]["expiresAt"], 7200);
        assert_eq!(object["metadata"]["labels"][USER_LABEL], "ada");
        assert_eq!(object["metadata"]["labels"][EXPIRY_BUCKET_LABEL], "2");
        assert_eq!(object["metadata"]["ownerReferences"][0]["uid"], "u-1");
        let hash = object["spec"]["tokenHash"].as_str().unwrap();
        assert_eq!(hash, zeabur_identity_api::token_hash(token.as_bytes()));
        assert!(!object.to_string().contains(secret));
        assert_eq!(
            link("https://id.example.com/", &token),
            format!("https://id.example.com/setup#token={token}")
        );
    }

    #[test]
    fn a_new_admin_is_an_admin_account_and_a_member_a_regular_one() {
        let admin = serde_json::to_value(new_user("ns", "cy", Some(" Cy "), true)).unwrap();
        assert_eq!(admin["spec"].get("groups"), None);
        assert_eq!(admin["spec"]["accountType"], "Admin");
        assert_eq!(admin["spec"]["displayName"], "Cy");
        let member = serde_json::to_value(new_user("ns", "cy", None, false)).unwrap();
        assert_eq!(member["spec"].get("groups"), None);
        assert_eq!(member["spec"]["accountType"], "Regular");
    }

    #[test]
    fn the_admin_role_changes_only_the_account_type() {
        let user: User = serde_json::from_value(json!({
            "metadata": {"name": "bob", "uid": "u", "resourceVersion": "7"},
            "spec": {"username": "bob", "groups": ["dev"]}
        }))
        .unwrap();
        let patch = json!(admin_patch(&user, true).unwrap());
        assert_eq!(patch[1]["value"], "7");
        assert_eq!(patch[2]["path"], "/spec/accountType");
        assert_eq!(patch[2]["value"], "Admin");
        assert_eq!(admin_patch(&user, false), None);
    }

    /// Zeabur reads and writes Zeabur Identity's objects with `zeabur-identity-api` at the
    /// release its chart installs.
    #[test]
    fn identity_api_matches_the_chart() {
        #[derive(serde::Deserialize)]
        struct Chart {
            dependencies: Vec<Dependency>,
        }
        #[derive(serde::Deserialize)]
        struct Dependency {
            name: String,
            version: String,
        }
        let lock = include_str!("../../../../Cargo.lock");
        let chart: Chart =
            serde_saphyr::from_str(include_str!("../../../../deploy/chart/zeabur/Chart.yaml"))
                .unwrap();
        let chart = chart
            .dependencies
            .into_iter()
            .find(|d| d.name == "identity")
            .map(|d| format!("v{}", d.version));
        let tag = lock
            .lines()
            .find_map(|line| {
                line.strip_prefix("source = \"git+https://github.com/zeabur-oss/identity?tag=")
            })
            .and_then(|rest| rest.split_once('#'))
            .map(|(tag, _)| tag);
        assert_eq!(
            tag,
            chart.as_deref(),
            "move zeabur-identity-api in Cargo.toml and the identity dependency in \
             deploy/chart/zeabur/Chart.yaml together"
        );
    }
}
