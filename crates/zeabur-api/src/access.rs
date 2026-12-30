//! How a handler gets a [`Cluster`] for the person making the request.
//!
//! The port returns boxed futures, so it is a trait object: handlers are not generic, and one
//! router serves local mode (one person, their kubeconfig), the in-cluster server (a client per
//! request, from the person's token) and tests (an in-memory cluster).
//!
//! There is one way to the cluster for a request, [`ClusterAccess::for_request`]. An admin
//! account acts with its full rights directly.

use std::pin::Pin;
use std::sync::Arc;

use axum::http::request::Parts;
use zeabur_core::problem::Problem;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, UserToken};

/// A person's bearer token for kube-apiserver, as the session holds it now.
#[derive(Clone)]
pub struct Handoff {
    /// The token.
    pub token: UserToken,
    /// When it expires.
    pub expires_at: Timestamp,
}

impl std::fmt::Debug for Handoff {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Handoff")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// The answer of [`ClusterAccess::renewed`].
pub type Renewed<'a> =
    Pin<Box<dyn Future<Output = Result<Arc<dyn Cluster>, Box<Problem>>> + Send + 'a>>;

/// Gives each request the cluster connection of the person who made it.
pub trait ClusterAccess: Send + Sync + 'static {
    /// The connection for this request, or the problem that prevents one (not signed in, …).
    /// Every read, write and terminal goes through it.
    ///
    /// # Errors
    ///
    /// When the request carries no usable identity.
    fn for_request(&self, parts: &Parts) -> Result<Arc<dyn Cluster>, Box<Problem>>;

    /// The person's connection now, for work that outlasts the token of
    /// [`ClusterAccess::for_request`].
    fn renewed<'a>(&'a self, parts: &'a Parts) -> Renewed<'a> {
        Box::pin(std::future::ready(self.for_request(parts)))
    }

    /// The token of [`ClusterAccess::for_request`], to hand to a tools pod (see the `tools`
    /// module). Local mode and tests have no token to hand over.
    fn handoff(&self, _parts: &Parts) -> Option<Handoff> {
        None
    }

    /// Turns `true` or closes when the session of the person of [`ClusterAccess::for_request`]
    /// ends; their open terminals and uploads close then. `None` where nobody signs in.
    fn signed_out(&self, _parts: &Parts) -> Option<tokio::sync::watch::Receiver<bool>> {
        None
    }

    /// Whether people sign in to this server (and can sign out), as opposed to local mode.
    fn signs_in(&self) -> bool {
        false
    }

    /// The origin people open this server at (`https://zeabur.example.com`), when it is
    /// configured; a WebSocket handshake must come from a page of it. `None` (local mode): the
    /// handshake's `Origin` is compared with its `Host`.
    fn public_origin(&self) -> Option<&str> {
        None
    }
}

/// One connection for every request: local mode, where the person is whoever started the
/// process (and the local guard already checked the request came from them), and tests.
#[derive(Clone)]
pub struct SingleCluster(pub Arc<dyn Cluster>);

impl std::fmt::Debug for SingleCluster {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SingleCluster").finish_non_exhaustive()
    }
}

impl ClusterAccess for SingleCluster {
    fn for_request(&self, _parts: &Parts) -> Result<Arc<dyn Cluster>, Box<Problem>> {
        Ok(Arc::clone(&self.0))
    }
}

/// Why the server cannot use a permission of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum OwnAccessError {
    /// The ServiceAccount lacks the permission.
    DisabledByAdmin,
    /// The server could not check its permission.
    Unavailable,
}

struct Decision {
    request: zeabur_core::problem::Denied,
    until: tokio::time::Instant,
    allowed: bool,
}

/// Only the server's reviews are reusable across requests.
pub struct OwnAccess {
    pub(crate) client: Option<Arc<dyn Cluster>>,
    decisions: std::sync::Mutex<Vec<Decision>>,
}

impl std::fmt::Debug for OwnAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OwnAccess").finish_non_exhaustive()
    }
}

impl OwnAccess {
    pub(crate) fn new(client: Option<Arc<dyn Cluster>>) -> Arc<Self> {
        Arc::new(Self {
            client,
            decisions: std::sync::Mutex::default(),
        })
    }

    pub(crate) async fn check(
        &self,
        request: zeabur_core::problem::Denied,
    ) -> Result<(), OwnAccessError> {
        use std::time::Duration;

        use tokio::time::{Instant, timeout};
        let client = self.client.as_ref().ok_or(OwnAccessError::Unavailable)?;
        let now = Instant::now();
        let lock = || {
            self.decisions
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        let cached = lock()
            .iter()
            .find(|d| d.request == request && d.until > now)
            .map(|d| d.allowed);
        let allowed = if let Some(answer) = cached {
            answer
        } else {
            let Ok(Ok(answer)) =
                timeout(Duration::from_secs(2), client.review_access(&request)).await
            else {
                return Err(OwnAccessError::Unavailable);
            };
            let mut decisions = lock();
            decisions.retain(|d| d.until > now && d.request != request);
            if decisions.len() < 16 {
                decisions.push(Decision {
                    request,
                    until: now + Duration::from_secs(5),
                    allowed: answer,
                });
            }
            answer
        };
        allowed.then_some(()).ok_or(OwnAccessError::DisabledByAdmin)
    }
}

/// The in-cluster server's ServiceAccount.
#[must_use]
pub fn connect(path: Option<&std::path::Path>) -> Option<Arc<dyn Cluster>> {
    let path = path?;
    match zeabur_kube::ClusterEndpoint::in_cluster()
        .and_then(|endpoint| zeabur_kube::UserClient::with_token_file(&endpoint, path))
    {
        Ok(client) => Some(Arc::new(client)),
        Err(error) => {
            tracing::warn!(%error, "Zeabur cannot use its service account");
            None
        }
    }
}
