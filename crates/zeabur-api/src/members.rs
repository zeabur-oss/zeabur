//! Members, kept in Zeabur Identity's custom resources. One's own account is not read here (see
//! [`crate::account`]).
//!
//! The people Zeabur Identity signs in, their passkeys and their one-time setup links are read
//! and changed through `identity.zeabur.com/v1alpha1` (`User`, `Credential`, `Invitation`,
//! `Grant`, `OAuthClient`) in its namespace.
//!
//! # Rights
//!
//! Like everything else, every read and write goes to kube-apiserver as the person, so RBAC
//! decides: Zeabur Identity's install binds `zeabur:admins` to `cluster-admin`, and only admin
//! accounts (`accountType: Admin`) carry that group, so in practice an admin manages members, and
//! everyone else sees the refusal with the rule it needs. A member who is not an admin has the
//! rights of the [`access`] bindings: Developer or Viewer in chosen projects, and the names of
//! nodes and projects. RBAC cannot narrow a `list` to the objects labelled with one's name
//! ([k8s-rbac-names]), which is why one's own passkeys are managed at the issuer instead.
//!
//! # Setup links
//!
//! A setup link is an `Invitation`, made as `zeabur-identityctl invite` makes one: a token
//! `<invitation name>.<32 random bytes, base64url>`, of which only `sha256:<hex>` is stored in
//! `spec.tokenHash`, and the link `<issuer>/setup#token=<token>`, the token in the fragment so it
//! never reaches a server log. Zeabur Identity redeems it with `--invitations` only; the answer
//! says whether its Deployment has that, where it can be read. An invitation for a user who
//! already has passkeys adds one more; a reset first deletes the user's invitations, credentials
//! and grants, in that order (each invitation could enrol a passkey into the recovered account),
//! matching by username. This does not clear Identity's separate setup Secret.
//!
//! # Removing
//!
//! A member is removed as Zeabur Identity's documentation says: their invitations, credentials
//! and grants first, then the `User`, so no credential outlives the user and signs in as a new
//! user of the same name. Nobody removes themselves here or their own last passkey, even
//! when another sign-in method is available.
//!
//! # Connected apps
//!
//! An app that members sign in to is an `OAuthClient` ([`apps`]). Only a cluster administrator
//! reads or changes them. The clients of Zeabur itself and of kubectl do not change here.
//!
//! # Labels and last use
//!
//! Passkey and linked account specs are immutable. Passwords and their second factors change
//! in place. Zeabur Identity keeps the name given to a passkey after enrolment in
//! `status.label`, which takes the place of `spec.passkey.label`. It keeps the last passkey
//! sign-in in `status.lastUsedAt` (Unix seconds). A member's last sign-in is the latest of
//! those times and of their grants' `authTime`.
//!
//! [k8s-rbac-names]: https://kubernetes.io/docs/reference/access-authn-authz/rbac/#referring-to-resources

pub mod access;
pub(crate) mod apps;
mod directory;
pub(crate) mod handlers;
pub(crate) mod plan;
pub(crate) mod token_rights;
mod tokens;
mod writes;

pub use apps::{AppCredentials, ConnectedAppView, ConnectedAppsView};
pub use directory::{
    InvitationView, LinkedAccountView, MemberRole, MemberView, MembersView, PasskeyView,
    PasswordView, SetupLinks,
};
pub use plan::{MemberApplied, MemberApply, MemberPlan};
pub use tokens::{ApiTokenView, IssuedTokenView};
pub use writes::{SetupLinkRequest, SetupLinkView};
use zeabur_identity_api::credential::CredentialKind;
use zeabur_identity_api::user::AccountType;
pub use zeabur_identity_api::{
    EXPIRES_AT_ANNOTATION, EXPIRY_BUCKET_LABEL, GROUP, IDENTITY_PREFIX as USER_PREFIX, USER_LABEL,
};
pub use zeabur_plan::members::{AppKind, MemberChange};

/// Its version.
pub const VERSION: &str = "v1alpha1";
/// `apiVersion` of its objects.
pub const API_VERSION: &str = "identity.zeabur.com/v1alpha1";
/// The namespace Zeabur Identity installs into by default.
pub const DEFAULT_NAMESPACE: &str = "zeabur-identity";
/// The group Zeabur Identity's admins are in, bound to `cluster-admin`.
pub const ADMINS_GROUP: &str = "zeabur:admins";
/// The Identity Deployment, read for its issuer and whether it redeems invitations.
pub const DEPLOYMENT: &str = "zeabur-identity";

/// Whether `you` (the person's Kubernetes user name) is an admin account with a device-bound
/// passkey: one whose authenticator reported the WebAuthn backup eligibility flag unset.
pub(crate) async fn has_device_bound_passkey(
    cluster: &dyn zeabur_kube::Cluster,
    namespace: &str,
    you: &str,
) -> Result<bool, crate::error::ApiError> {
    let Some(username) = you.strip_prefix(USER_PREFIX) else {
        return Ok(false);
    };
    let directory = handlers::directory(cluster, namespace).await?;
    let admin = directory
        .user(username)
        .is_some_and(|u| u.spec.account_type == AccountType::Admin);
    Ok(admin
        && directory.credentials.iter().any(|c| {
            c.spec.user == username
                && matches!(&c.spec.kind, CredentialKind::Passkey(p) if !p.backup_eligible)
        }))
}
