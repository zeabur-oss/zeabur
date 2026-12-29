//! Apps that members sign in to: each is an `OAuthClient` of Zeabur Identity. A cluster
//! administrator changes them through member plans ([`super::plan`]).
//!
//! The secret of an app is made at apply and is only in the answer to it. The object keeps its
//! hash.

use axum::extract::State;
use serde::{Deserialize as _, Serialize};
use serde_json::json;
use url::Url;
use utoipa::ToSchema;
use zeabur_core::crypto::random_token;
use zeabur_core::message::Message;
use zeabur_core::problem::{Kind, Problem};
use zeabur_identity_api::client::{
    ClientType, GrantType, MAX_DISPLAY_NAME, MAX_REDIRECT_URIS, OAuthClient, OAuthClientSpec,
};
use zeabur_identity_api::registration::{MAX_CLIENT_ID, SECRET_BYTES, redirect_uri_allowed};
use zeabur_identity_api::token_hash;
use zeabur_kube::Cluster;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_model::status::FIELD_VALUE_INVALID;
use zeabur_model::{Status, StatusCause};
use zeabur_plan::members::{AppKind, MemberChange};
use zeabur_plan::{FILLED_AT_APPLY, Write};

use super::directory::{IdentityKind, Named, Read, read, read_error, setup_links};
use super::handlers::not_installed;
use super::plan::{get, identity_target, plain};
use super::writes::{bad, managed, refuse};
use crate::error::{ApiError, Problems, to_json};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::settings::IdentitySettings;
use crate::writes::ClusterWrite;

/// The client that `kubectl` signs in with, which Zeabur's chart makes.
const KUBECTL: &str = "kubectl";
/// The audience of a token that kube-apiserver accepts.
const CLUSTER: &str = "kubernetes";
const KIND: IdentityKind = IdentityKind::OAuthClient;
const SECRET_HASH: &str = "/spec/secretHash";
/// The random bytes at the end of a client ID.
const ID_BYTES: usize = 4;

/// The apps that members can sign in to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConnectedAppsView {
    /// Zeabur Identity's address, which each app needs; absent when it is not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issuer: Option<String>,
    /// The apps by name, those that Zeabur uses last.
    pub items: Vec<ConnectedAppView>,
    /// The apps that could not be read, and why.
    pub errors: Vec<Status>,
}

/// One app that members can sign in to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConnectedAppView {
    /// Its client ID.
    pub client_id: String,
    /// Its name, or its client ID when it has none.
    pub name: String,
    /// Where it runs.
    pub kind: AppKind,
    /// The addresses a sign-in may return to. Empty for an app that signs in with a code only.
    pub addresses: Vec<String>,
    /// Where people open it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_url: Option<String>,
    /// Whether it can act on the cluster as each person who signs in.
    pub cluster_access: bool,
    /// The other services it can get tokens for. With any, its cluster access does not change
    /// here: it must then name one service in each request.
    pub other_audiences: Vec<String>,
    /// Whether Zeabur or kubectl signs in with it, so it does not change here.
    pub used_by_zeabur: bool,
}

/// What to enter in an app, shown once.
#[derive(Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AppCredentials {
    /// Its client ID.
    pub client_id: String,
    /// Its new secret, for an app on a server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
}

impl std::fmt::Debug for AppCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppCredentials")
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

impl ConnectedAppView {
    fn new(client: OAuthClient, identity: &IdentitySettings) -> Self {
        let client_id = client.name().to_owned();
        let OAuthClientSpec {
            display_name,
            kind,
            redirect_uris,
            audiences,
            home_url,
            ..
        } = client.spec;
        Self {
            name: display_name.unwrap_or_else(|| client_id.clone()),
            kind: match kind {
                ClientType::Confidential => AppKind::Server,
                ClientType::Public => AppKind::Device,
            },
            addresses: redirect_uris,
            home_url,
            cluster_access: audiences.iter().any(|a| a == CLUSTER),
            other_audiences: audiences.into_iter().filter(|a| a != CLUSTER).collect(),
            used_by_zeabur: used_by_zeabur(identity, &client_id),
            client_id,
        }
    }
}

fn used_by_zeabur(identity: &IdentitySettings, client_id: &str) -> bool {
    client_id == identity.client_id || client_id == KUBECTL
}

async fn require_admin(cluster: &dyn Cluster) -> Result<(), ApiError> {
    let why = "an app can act with the rights of the people who sign in to it.";
    crate::cluster::require_admin(cluster, "connected apps", why).await
}

/// The apps that members can sign in to with Zeabur.
#[utoipa::path(get, path = "/api/v1/members/apps", tag = "members",
    operation_id = "listConnectedApps",
    responses((status = 200, body = ConnectedAppsView),
              Problems<401>,
              Problems<403>,
              Problems<404>))]
pub(crate) async fn list(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<ConnectedAppsView>, ApiError> {
    let identity = &state.settings.identity;
    let namespace = identity.namespace.as_str();
    require_admin(cluster.as_ref()).await?;
    let (clients, links) = futures_util::join!(
        read::<OAuthClient>(cluster.as_ref(), namespace, KIND),
        setup_links(cluster.as_ref(), identity),
    );
    let clients = match clients.map_err(|e| read_error(e, namespace, KIND))? {
        Read::Objects(clients) => clients,
        Read::NotInstalled => return Err(not_installed(namespace)),
    };
    let mut items: Vec<_> = clients
        .objects
        .into_iter()
        .map(|client| ConnectedAppView::new(client, identity))
        .collect();
    items.sort_by_cached_key(|app| {
        (
            app.used_by_zeabur,
            app.name.to_lowercase(),
            app.client_id.clone(),
        )
    });
    Ok(Json(ConnectedAppsView {
        issuer: links.issuer,
        items,
        errors: clients.undecoded,
    }))
}

/// Refuses a change to an app by anyone but a cluster administrator, and any change to an app
/// that Zeabur uses. Another change passes.
pub(crate) async fn check(
    cluster: &dyn Cluster,
    identity: &IdentitySettings,
    change: &MemberChange,
) -> Result<(), ApiError> {
    let client_id = match change {
        MemberChange::ConnectApp { .. } => return require_admin(cluster).await,
        MemberChange::EditApp { client_id, .. }
        | MemberChange::ReplaceAppSecret { client_id }
        | MemberChange::DisconnectApp { client_id } => client_id,
        MemberChange::Invite { .. }
        | MemberChange::Access { .. }
        | MemberChange::Project { .. }
        | MemberChange::Remove { .. }
        | MemberChange::CreateToken { .. }
        | MemberChange::TokenAccess { .. }
        | MemberChange::RenewToken { .. }
        | MemberChange::DeleteToken { .. } => return Ok(()),
    };
    require_admin(cluster).await?;
    refuse_used_by_zeabur(identity, client_id)
}

fn refuse_used_by_zeabur(identity: &IdentitySettings, client_id: &str) -> Result<(), ApiError> {
    if used_by_zeabur(identity, client_id) {
        return Err(refuse(
            "Zeabur needs this app to sign people in, so it cannot be changed here.",
            "Change it with the values of the Zeabur chart.",
            "apps.usedByZeabur",
        ));
    }
    Ok(())
}

/// Refuses a write of an object that Zeabur uses to sign people in: the `OAuthClient` of Zeabur or
/// of kubectl, in any version of its API.
pub(crate) fn refuse_write(
    identity: &IdentitySettings,
    namespace: &str,
    target: &zeabur_plan::Target,
) -> Result<(), ApiError> {
    let group = target.api_version.split_once('/').map(|(group, _)| group);
    if namespace == identity.namespace
        && group == Some(super::GROUP)
        && target.plural == KIND.plural()
    {
        return refuse_used_by_zeabur(identity, &target.name);
    }
    Ok(())
}

/// The write that `change` needs; none when nothing changes.
pub(crate) async fn compute(
    cluster: &dyn Cluster,
    identity: &IdentitySettings,
    change: &MemberChange,
) -> Result<Vec<ClusterWrite>, ApiError> {
    let namespace = identity.namespace.as_str();
    let write = match change {
        MemberChange::ConnectApp {
            name,
            addresses,
            home_url,
            ..
        } => {
            check_name(name)?;
            check_addresses(addresses, &[])?;
            check_home_url(home_url.as_deref())?;
            let client_id = new_client_id(name)?;
            let client = new_client(namespace, &client_id, change)
                .ok_or_else(|| bad("The change connects no app."))?;
            let body = to_json(&client)?;
            let target = identity_target(KIND, namespace, &client_id);
            Some(ClusterWrite::create(target, body.clone(), &body))
        }
        MemberChange::EditApp { client_id, .. } => {
            edit(&existing(cluster, namespace, client_id).await?, change)?
        }
        MemberChange::ReplaceAppSecret { client_id } => {
            let client = existing(cluster, namespace, client_id).await?;
            if client.spec.kind == ClientType::Public {
                return Err(bad(format!("The app {client_id} has no secret.")));
            }
            let mut after = client.clone();
            after.spec.secret_hash = Some(FILLED_AT_APPLY.to_owned());
            let replace = json!({"op": "add", "path": SECRET_HASH, "value": FILLED_AT_APPLY});
            Some(patch(&client, vec![replace], &after))
        }
        MemberChange::DisconnectApp { client_id } => {
            let client = existing(cluster, namespace, client_id).await?;
            let target = identity_target(KIND, namespace, client_id);
            Some(ClusterWrite {
                before_yaml: crate::writes::yaml(&plain(hidden(&client))),
                ..ClusterWrite::delete(target, client.metadata.uid.clone(), None)
            })
        }
        MemberChange::Invite { .. }
        | MemberChange::Access { .. }
        | MemberChange::Project { .. }
        | MemberChange::Remove { .. }
        | MemberChange::CreateToken { .. }
        | MemberChange::TokenAccess { .. }
        | MemberChange::RenewToken { .. }
        | MemberChange::DeleteToken { .. } => None,
    };
    Ok(write.into_iter().collect())
}

async fn existing(
    cluster: &dyn Cluster,
    namespace: &str,
    client_id: &str,
) -> Result<OAuthClient, ApiError> {
    get(cluster, &KIND.resource(), Some(namespace), client_id)
        .await?
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!("There is no connected app {client_id}."),
            ))
        })
}

/// `client` as a plan shows it, without the hash of its secret.
fn hidden(client: &OAuthClient) -> OAuthClient {
    let mut shown = client.clone();
    if let Some(hash) = &mut shown.spec.secret_hash {
        zeabur_graph::manifest::HIDDEN.clone_into(hash);
    }
    shown
}

/// A patch of `client` as read, shown as it was and as `after`.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn patch(
    client: &OAuthClient,
    operations: Vec<serde_json::Value>,
    after: &OAuthClient,
) -> ClusterWrite {
    let meta = &client.metadata;
    let read =
        json!({"op": "test", "path": "/metadata/resourceVersion", "value": meta.resource_version});
    let namespace = meta.namespace.as_deref().unwrap_or_default();
    ClusterWrite::new(
        identity_target(KIND, namespace, client.name()),
        Write::patch(
            meta.uid.as_deref(),
            std::iter::once(read).chain(operations).collect(),
        ),
        Some(&plain(hidden(client))),
        Some(&plain(after)),
    )
}

/// The patch that gives `client` what `change` asks for, `None` when it has it.
fn edit(client: &OAuthClient, change: &MemberChange) -> Result<Option<ClusterWrite>, ApiError> {
    let MemberChange::EditApp {
        name,
        addresses,
        home_url,
        cluster_access,
        ..
    } = change
    else {
        return Ok(None);
    };
    let held = &client.spec;
    let mut after = hidden(client);
    let mut operations = Vec::new();
    let mut set = |field: &str, value: Option<_>| {
        let path = format!("/spec/{field}");
        operations.push(value.map_or_else(
            || json!({"op": "remove", "path": path}),
            |value| json!({"op": "add", "path": path, "value": value}),
        ));
    };

    let name = name.trim();
    let shown = held.display_name.as_deref();
    if name != shown.unwrap_or_else(|| client.name()) {
        check_name(name)?;
        after.spec.display_name = Some(name.to_owned());
        set("displayName", Some(plain(name)));
    }
    if *addresses != held.redirect_uris {
        let returns = held.grant_types.as_deref().unwrap_or(&GrantType::DEFAULT);
        if !returns.contains(&GrantType::AuthorizationCode) {
            return Err(bad("This app signs in with a code and uses no address."));
        }
        check_addresses(addresses, &held.redirect_uris)?;
        after.spec.redirect_uris.clone_from(addresses);
        set("redirectUris", Some(plain(addresses)));
    }
    let home_url = home_url.as_deref();
    if home_url != held.home_url.as_deref() {
        check_home_url(home_url)?;
        after.spec.home_url = home_url.map(as_a_browser_writes);
        set("homeUrl", after.spec.home_url.as_ref().map(plain));
    }
    if *cluster_access != held.audiences.iter().any(|a| a == CLUSTER) {
        if held.audiences.iter().any(|a| a != CLUSTER) {
            return Err(refuse(
                "This app also gets tokens for other services, so its cluster access cannot \
                 change here.",
                "Change spec.audiences of its OAuthClient, and the app's own settings.",
                "apps.otherAudiences",
            ));
        }
        after.spec.audiences = audiences(*cluster_access);
        set("audiences", Some(plain(&after.spec.audiences)));
    }
    Ok((!operations.is_empty()).then(|| patch(client, operations, &after)))
}

fn audiences(cluster_access: bool) -> Vec<String> {
    cluster_access
        .then(|| CLUSTER.to_owned())
        .into_iter()
        .collect()
}

/// The `OAuthClient` for a new app, its secret's hash left to the apply.
fn new_client(namespace: &str, client_id: &str, change: &MemberChange) -> Option<OAuthClient> {
    let MemberChange::ConnectApp {
        name,
        kind,
        addresses,
        home_url,
        cluster_access,
    } = change
    else {
        return None;
    };
    Some(OAuthClient {
        metadata: ObjectMeta {
            name: Some(client_id.to_owned()),
            namespace: Some(namespace.to_owned()),
            labels: Some(managed()),
            ..ObjectMeta::default()
        },
        spec: OAuthClientSpec {
            display_name: Some(name.trim().to_owned()),
            kind: match kind {
                AppKind::Server => ClientType::Confidential,
                AppKind::Device => ClientType::Public,
            },
            grant_types: None,
            redirect_uris: addresses.clone(),
            audiences: audiences(*cluster_access),
            secret_hash: (*kind == AppKind::Server).then(|| FILLED_AT_APPLY.to_owned()),
            id_token_signing_alg: None,
            home_url: home_url.as_deref().map(as_a_browser_writes),
        },
    })
}

/// The start of the client ID of an app called `name`: its letters and digits that a client ID can
/// have, or `app`.
fn id_prefix(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let mut prefix = words.join("-").to_ascii_lowercase();
    prefix.truncate(MAX_CLIENT_ID - 2 * ID_BYTES - 1);
    let prefix = prefix.trim_end_matches('-');
    if prefix.is_empty() { "app" } else { prefix }.to_owned()
}

fn new_client_id(name: &str) -> Result<String, ApiError> {
    Ok(format!("{}-{}", id_prefix(name), random::<ID_BYTES>()?))
}

/// Whether [`new_client_id`] can give `client_id` to an app called `name`.
fn is_id_of(client_id: &str, name: &str) -> bool {
    client_id
        .strip_prefix(&id_prefix(name))
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|random| {
            random.len() == 2 * ID_BYTES
                && random
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
}

fn random<const N: usize>() -> Result<String, ApiError> {
    random_token::<N>().map_err(|_random| {
        ApiError::from(Problem::new(
            Kind::Internal,
            "Zeabur could not make a random value.",
        ))
    })
}

fn check_name(name: &str) -> Result<(), ApiError> {
    let length = name.trim().chars().count();
    if length == 0 || length > MAX_DISPLAY_NAME {
        return Err(bad(format!(
            "An app needs a name of at most {MAX_DISPLAY_NAME} characters."
        )));
    }
    Ok(())
}

/// A refusal of the value in `field`, which a form shows there.
fn invalid(field: String, summary: Message, detail: &str) -> ApiError {
    let mut problem = Problem::new(Kind::BadRequest, detail);
    problem.summary = summary;
    problem.fields = vec![StatusCause {
        reason: FIELD_VALUE_INVALID.to_owned(),
        message: detail.to_owned(),
        field,
    }];
    ApiError::from(problem)
}

/// Checks the addresses that are not among `held`, which Zeabur Identity took already.
fn check_addresses(addresses: &[String], held: &[String]) -> Result<(), ApiError> {
    if addresses.is_empty() || addresses.len() > MAX_REDIRECT_URIS {
        return Err(bad(format!(
            "An app needs 1 to {MAX_REDIRECT_URIS} sign-in addresses."
        )));
    }
    for (index, address) in addresses.iter().enumerate() {
        if held.contains(address) {
            continue;
        }
        let field = format!("addresses[{index}]");
        if address.contains('*') {
            return Err(invalid(
                field,
                Message::new("apps.address.wildcard"),
                "A sign-in address cannot contain *. Enter each one in full.",
            ));
        }
        if redirect_uri_allowed(address) {
            continue;
        }
        let (summary, detail) = match Url::parse(address) {
            Ok(url) if redirect_uri_allowed(url.as_str()) => (
                Message::new("apps.address.written").with("address", url.as_str()),
                format!("Write this address as {url}."),
            ),
            Ok(url) if url.scheme() == "http" => (
                Message::new("apps.address.https"),
                "Start the address with https://. http:// works only for 127.0.0.1 and [::1]."
                    .to_owned(),
            ),
            Ok(_) | Err(_) => (
                Message::new("apps.address.invalid"),
                "Enter a complete address, such as https://app.example.com/callback.".to_owned(),
            ),
        };
        return Err(invalid(field, summary, &detail));
    }
    Ok(())
}

/// `url` as a browser writes it, which Zeabur Identity requires; as it is when it does not parse.
fn as_a_browser_writes(url: &str) -> String {
    Url::parse(url).map_or_else(|_invalid| url.to_owned(), String::from)
}

fn check_home_url(url: Option<&str>) -> Result<(), ApiError> {
    let Some(url) = url.map(as_a_browser_writes) else {
        return Ok(());
    };
    if url.starts_with("https://") && redirect_uri_allowed(&url) {
        return Ok(());
    }
    Err(invalid(
        "homeUrl".to_owned(),
        Message::new("apps.homeUrl"),
        "Enter a complete address that starts with https://.",
    ))
}

/// Whether `write` is one that a plan of `change` makes, with Zeabur Identity in `namespace`.
pub(crate) fn makes(namespace: &str, change: &MemberChange, write: &ClusterWrite) -> bool {
    let target = &write.target;
    if !target.is(super::GROUP, KIND.plural()) || target.namespace != namespace {
        return false;
    }
    match (change, &write.write) {
        (MemberChange::ConnectApp { name, .. }, Write::Create { body }) => {
            is_id_of(&target.name, name)
                && new_client(namespace, &target.name, change)
                    .is_some_and(|client| plain(client) == *body)
        }
        (MemberChange::EditApp { client_id, .. }, Write::Patch { .. }) => {
            target.name == *client_id
                && patches_only(
                    write,
                    &[
                        "/spec/displayName",
                        "/spec/redirectUris",
                        "/spec/homeUrl",
                        "/spec/audiences",
                    ],
                )
        }
        (MemberChange::ReplaceAppSecret { client_id }, Write::Patch { .. }) => {
            target.name == *client_id && patches_only(write, &[SECRET_HASH])
        }
        (MemberChange::DisconnectApp { client_id }, Write::Delete { .. }) => {
            target.name == *client_id
        }
        _ => false,
    }
}

/// Whether each operation of `write` tests the object as read, or sets or removes one of `paths`.
fn patches_only(write: &ClusterWrite, paths: &[&str]) -> bool {
    matches!(&write.write, Write::Patch { operations, .. }
    if operations.iter().all(|op| {
        op["op"] == "test"
            || ((op["op"] == "add" || op["op"] == "remove")
                && paths.iter().any(|path| op["path"] == *path))
    }))
}

/// Puts the hash of a new secret in the write that waits for one. Returns what to enter in the
/// app.
pub(crate) fn fill(
    change: &MemberChange,
    writes: &mut [ClusterWrite],
) -> Result<Option<AppCredentials>, ApiError> {
    let kind = match change {
        MemberChange::ConnectApp { kind, .. } => *kind,
        MemberChange::ReplaceAppSecret { .. } => AppKind::Server,
        MemberChange::EditApp { .. }
        | MemberChange::DisconnectApp { .. }
        | MemberChange::Invite { .. }
        | MemberChange::Access { .. }
        | MemberChange::Project { .. }
        | MemberChange::Remove { .. }
        | MemberChange::CreateToken { .. }
        | MemberChange::TokenAccess { .. }
        | MemberChange::RenewToken { .. }
        | MemberChange::DeleteToken { .. } => return Ok(None),
    };
    let [write] = writes else {
        return Err(bad(
            "A change to an app is the one write its plan returned.",
        ));
    };
    let client_id = write.target.name.clone();
    if kind == AppKind::Device {
        return Ok(Some(AppCredentials {
            client_id,
            secret: None,
        }));
    }
    let secret = random::<SECRET_BYTES>()?;
    let hash = token_hash(secret.as_bytes());
    match &mut write.write {
        Write::Create { body } => {
            let mut client = OAuthClient::deserialize(&*body)
                .map_err(|e| bad(format!("The app does not read: {e}.")))?;
            client.spec.secret_hash = Some(hash);
            *body = to_json(&client)?;
        }
        Write::Patch { operations, .. } => {
            operations.retain(|op| op["op"] == "test");
            operations.push(json!({"op": "add", "path": SECRET_HASH, "value": hash}));
        }
        Write::MergePatch { .. }
        | Write::Apply { .. }
        | Write::EphemeralContainers { .. }
        | Write::Delete { .. } => return Err(bad("A new secret needs a create or a patch.")),
    }
    Ok(Some(AppCredentials {
        client_id,
        secret: Some(secret),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_id_is_made_from_the_name_with_a_random_end() {
        for (name, prefix) in [
            ("Grafana", "grafana"),
            ("  Argo CD (prod) ", "argo-cd-prod"),
            ("監控", "app"),
            ("kubectl", "kubectl"),
        ] {
            let id = new_client_id(name).unwrap();
            assert!(id.starts_with(&format!("{prefix}-")), "{id}");
            assert!(is_id_of(&id, name), "{id}");
        }
        let long = new_client_id(&"a b".repeat(60)).unwrap();
        assert!(long.len() <= MAX_CLIENT_ID, "{long}");
        for other in [
            "grafana",
            "kubectl",
            "grafana-",
            "grafana-1234567G",
            "app-12345678",
        ] {
            assert!(!is_id_of(other, "Grafana"), "{other}");
        }
    }

    fn refused(addresses: &[&str], held: &[&str]) -> Option<(String, String)> {
        let owned = |list: &[&str]| list.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
        let error = check_addresses(&owned(addresses), &owned(held)).err()?;
        let field = error.0.fields.first().map(|f| f.field.clone());
        Some((error.0.summary.key.clone(), field.unwrap_or_default()))
    }

    #[test]
    fn a_refused_address_says_what_to_write_at_its_line() {
        const GOOD: &str = "https://grafana.example.com/login/generic_oauth";
        assert_eq!(
            refused(&[GOOD, "http://127.0.0.1:8000/", "http://[::1]/cb"], &[]),
            None
        );
        for (address, key) in [
            ("https://*.example.com/callback", "apps.address.wildcard"),
            ("https://grafana.example.com", "apps.address.written"),
            ("https://Grafana.example.com/cb", "apps.address.written"),
            ("http://grafana.example.com/cb", "apps.address.https"),
            ("http://localhost:3000/cb", "apps.address.https"),
            ("grafana.example.com/cb", "apps.address.invalid"),
            ("https://grafana.example.com/cb#top", "apps.address.invalid"),
            ("https://me@grafana.example.com/cb", "apps.address.invalid"),
            ("myapp://callback", "apps.address.invalid"),
            ("", "apps.address.invalid"),
        ] {
            assert_eq!(
                refused(&[GOOD, address], &[]),
                Some((key.to_owned(), "addresses[1]".to_owned())),
                "{address}"
            );
            assert_eq!(refused(&[GOOD, address], &[address]), None, "{address}");
        }
    }

    #[test]
    fn a_home_address_is_https_and_written_as_a_browser_does() {
        assert!(check_home_url(None).is_ok());
        assert!(check_home_url(Some("https://Grafana.example.com")).is_ok());
        assert_eq!(
            as_a_browser_writes("https://Grafana.example.com"),
            "https://grafana.example.com/"
        );
        for url in [
            "http://127.0.0.1/",
            "grafana.example.com",
            "javascript:alert(1)",
        ] {
            assert!(check_home_url(Some(url)).is_err(), "{url}");
        }
    }

    #[test]
    fn credentials_are_not_printed() {
        let credentials = AppCredentials {
            client_id: "grafana-12345678".to_owned(),
            secret: Some("hunter2".to_owned()),
        };
        assert!(!format!("{credentials:?}").contains("hunter2"));
    }
}
