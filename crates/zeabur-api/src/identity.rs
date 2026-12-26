//! `GET /api/v1/session`: how the person is signed in to Zeabur itself, as opposed to who the
//! cluster says they are (`whoami`).
//!
//! The web interface reads it to know whether it may offer signing out (only where people sign
//! in).

use std::future::Future;

use axum::extract::{FromRef, FromRequestParts};
use axum::http::request::Parts;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_identity_api::NAME_EXTRA_KEY;
use zeabur_kube::Identity;

use crate::error::{ApiError, Problems};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::members::{ADMINS_GROUP, USER_PREFIX};
use crate::own_terminal::{OwnTerminal, OwnTerminalUse};
use crate::views::WhoAmI;

/// How the person is signed in to Zeabur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    /// Whether people sign in to this server, and so can sign out. `false` on this machine
    /// (`zeaburctl ui`), which acts with the kubeconfig of whoever started it.
    pub signs_in: bool,
    /// How terminals open on the person's computer, when Zeabur runs there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own_terminal: Option<OwnTerminalUse>,
}

/// The session of the request, read through [`crate::access::ClusterAccess`].
pub(crate) struct Current(SessionView);

impl<S> FromRequestParts<S> for Current
where
    S: Send + Sync,
    AppState: FromRef<S>,
{
    type Rejection = ApiError;

    fn from_request_parts(
        parts: &mut Parts,
        state: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        let state = AppState::from_ref(state);
        let access = state.access;
        let view = access.for_request(parts).map(|_cluster| SessionView {
            signs_in: access.signs_in(),
            own_terminal: state.own_terminal.as_ref().map(OwnTerminal::used),
        });
        std::future::ready(view.map(Self).map_err(ApiError))
    }
}

/// How you are signed in to Zeabur: whether you can sign out.
#[utoipa::path(get, path = "/api/v1/session", tag = "identity", operation_id = "getSession",
    responses((status = 200, body = SessionView),
              Problems<401>))]
pub(crate) async fn get(Current(view): Current) -> Json<SessionView> {
    Json(view)
}

/// Who the cluster says you are.
#[utoipa::path(get, path = "/api/v1/whoami", tag = "identity",
    operation_id = "getWhoAmI",
    responses((status = 200, body = WhoAmI), Problems<401>))]
pub(crate) async fn whoami(Person(cluster): Person) -> Result<Json<WhoAmI>, ApiError> {
    let identity = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    Ok(Json(WhoAmI {
        member: identity.username.starts_with(USER_PREFIX),
        admin: identity.groups.iter().any(|g| g == ADMINS_GROUP),
        display_name: display_name(&identity).to_owned(),
        username: identity.username,
        groups: identity.groups,
    }))
}

/// The display name Zeabur Identity maps into `extra`, else the user name without its prefix.
fn display_name(identity: &Identity) -> &str {
    identity
        .extra
        .get(NAME_EXTRA_KEY)
        .and_then(|names| names.first())
        .filter(|name| !name.is_empty())
        .map(String::as_str)
        .or_else(|| identity.username.strip_prefix(USER_PREFIX))
        .unwrap_or(&identity.username)
}
