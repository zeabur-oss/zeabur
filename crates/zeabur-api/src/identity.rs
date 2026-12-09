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

use crate::error::{ApiError, Problems};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::members::{ADMINS_GROUP, USER_PREFIX};
use crate::views::WhoAmI;

/// How the person is signed in to Zeabur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    /// Whether people sign in to this server, and so can sign out. `false` on this machine
    /// (`zeaburctl ui`), which acts with the kubeconfig of whoever started it.
    pub signs_in: bool,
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
        let access = AppState::from_ref(state).access;
        let view = access.for_request(parts).map(|_cluster| SessionView {
            signs_in: access.signs_in(),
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
    let person = person_of(&identity.username).to_owned();
    Ok(Json(WhoAmI {
        member: identity.username.starts_with(USER_PREFIX),
        admin: identity.groups.iter().any(|g| g == ADMINS_GROUP),
        username: identity.username,
        person,
        groups: identity.groups,
    }))
}

/// The person a Kubernetes user name stands for: an OIDC user name carries the issuer's prefix
/// (`zeabur:ada@example.com`), which is not theirs. `system:` names are Kubernetes' own.
fn person_of(username: &str) -> &str {
    if username.starts_with("system:") {
        return username;
    }
    username
        .rsplit_once(':')
        .map_or(username, |(_prefix, person)| person)
}

#[cfg(test)]
mod tests {
    use super::person_of;

    #[test]
    fn an_oidc_prefix_is_not_the_person() {
        assert_eq!(person_of("zeabur:yjpan@example.com"), "yjpan@example.com");
        assert_eq!(person_of("oidc:issuer:ada"), "ada");
        assert_eq!(person_of("ada@example.com"), "ada@example.com");
        assert_eq!(
            person_of("system:serviceaccount:zeabur:zeabur"),
            "system:serviceaccount:zeabur:zeabur"
        );
    }
}
