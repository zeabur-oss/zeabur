//! Only a `SelfSubjectAccessReview` as the person can grant a read.
//! <https://kubernetes.io/docs/reference/access-authn-authz/authorization/#checking-api-access>

mod client;
mod direct;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub use direct::{Read, ServiceHttp, StoreHttp};
use tokio::time::timeout;
use zeabur_core::problem::{Denied, Status};
use zeabur_kube::k8s_openapi::api::core::v1::Namespace as NamespaceObject;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterError, ResourceRef, ServicePort};
use zeabur_modules::prometheus_api::Namespace;

use super::{HistoryVia, Question, Reader};
use crate::access::OwnAccessError;

const REVIEW: Duration = Duration::from_secs(5);
const PAGE: Duration = Duration::from_secs(30);
const GROUP: &str = "proxy.zeabur.com";
/// The server's own right to read history, in its namespace.
const OWN_GROUP: &str = "history.zeabur.com";

pub(super) struct Audit {
    started: Instant,
    user: Option<String>,
    project: String,
    question: &'static str,
    allowed: bool,
    bytes: AtomicUsize,
}

impl Audit {
    pub(super) fn new(project: &str, question: &'static str) -> Self {
        Self {
            started: Instant::now(),
            user: None,
            project: project.to_owned(),
            question,
            allowed: false,
            bytes: AtomicUsize::new(0),
        }
    }

    pub(super) async fn identify(&mut self, cluster: &dyn Cluster) {
        if let Ok(Ok(who)) = timeout(REVIEW, cluster.whoami()).await
            && !who.username.is_empty()
        {
            self.user = Some(who.username);
        }
    }
}

impl Drop for Audit {
    fn drop(&mut self) {
        tracing::info!(target: "audit", user = ?self.user.as_deref().unwrap_or("unknown"), project = ?self.project,
            question = self.question, allowed = self.allowed, bytes = self.bytes.load(Ordering::Relaxed),
            duration_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX));
    }
}

pub(super) struct Target<'a> {
    cluster: &'a dyn Cluster,
    service: &'a ServicePort,
    direct: Option<(&'a StoreHttp, u16)>,
    reader: &'a Reader,
    audit: &'a mut Audit,
}

pub(crate) struct Authorized<'a, Q> {
    namespace: &'a Namespace,
    since: Timestamp,
    target: Target<'a>,
    question: Q,
}

/// Only this grant can read disks, volumes or the store's status.
pub(super) struct ServiceGrant<'a>(Target<'a>);

fn refused(resource: &str, name: &str) -> Status {
    let mut status = Status::forbidden(
        "",
        resource,
        format!("You may not get {resource} for {name}."),
    );
    if let Some(details) = status.details.as_mut() {
        name.clone_into(&mut details.name);
    }
    status
}

async fn review(cluster: &dyn Cluster, request: &Denied) -> Result<bool, Status> {
    match timeout(REVIEW, cluster.review_access(request)).await {
        Ok(Ok(allowed)) => Ok(allowed),
        _ => Err(Status::from_code(
            503,
            "Kubernetes could not check the permission.",
        )),
    }
}

/// When the project was created. The stores keep history by name, so an earlier project of the
/// same name has its history there too.
async fn created(cluster: &dyn Cluster, project: &Namespace) -> Result<Timestamp, Status> {
    let unread = || Status::from_code(503, "Kubernetes did not say when the project was created.");
    let resource = ResourceRef::of::<NamespaceObject>();
    match timeout(
        REVIEW,
        cluster.get_object(&resource, None, project.as_str()),
    )
    .await
    {
        Ok(Ok(Some(object))) => object
            .metadata
            .creation_timestamp
            .map(|time| time.0)
            .ok_or_else(unread),
        Ok(Err(ClusterError::Status(status))) => Err(status),
        _ => Err(unread()),
    }
}

/// The store sees only Zeabur on its own connection, so the audit line has to name the person.
fn unnamed() -> Status {
    Status::from_code(503, "kube-apiserver did not say who you are.")
}

fn timed_out() -> Status {
    Status::from_code(503, "The store did not answer in time.")
}

impl<'a> Target<'a> {
    /// A metrics Service saved in Settings goes through the person's Kubernetes proxy only.
    /// The person needs get and patch on the zeabur-settings ConfigMap in Zeabur's namespace
    /// (create instead of patch for the first write). Logs have only a startup setting.
    pub(super) fn new(
        cluster: &'a dyn Cluster,
        service: &'a ServicePort,
        reader: &'a Reader,
        default: bool,
        audit: &'a mut Audit,
    ) -> Result<Self, Status> {
        let direct = reader
            .http
            .as_ref()
            .filter(|_| default)
            .zip(service.port.parse().ok());
        if direct.is_some() && audit.user.is_none() {
            return Err(unnamed());
        }
        Ok(Self {
            cluster,
            service,
            direct,
            reader,
            audit,
        })
    }

    /// The proxy path names the Service and port together.
    /// <https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/endpoints/request/requestinfo.go>
    async fn can_read_service(&self) -> Result<bool, Status> {
        let name = format!("{}:{}", self.service.name, self.service.port);
        let right = Denied::new(
            "get",
            "",
            "services/proxy",
            Some(&self.service.namespace),
            Some(&name),
        );
        review(self.cluster, &right).await
    }

    /// With project history on, only the right in the project opens the default store.
    pub(super) async fn project<Q: Question>(
        self,
        namespace: &'a Namespace,
        question: Q,
        via: &mut HistoryVia,
    ) -> Result<Option<Q::Output>, Status> {
        let target =
            if self.direct.is_some() {
                *via = HistoryVia::ProjectMember;
                let resource = Q::RIGHT.resource();
                let project = namespace.as_str();
                let right = Denied::new("get", GROUP, resource, Some(project), None);
                let member = review(self.cluster, &right).await?;
                let denied = || refused(&format!("{resource}.{GROUP}"), project);
                if !member && !self.can_read_service().await? {
                    return Err(denied());
                }
                let release =
                    self.reader.settings.namespace.as_deref().ok_or_else(|| {
                        Status::from_code(503, "The server namespace is unknown.")
                    })?;
                let own = Denied::new("get", OWN_GROUP, resource, Some(release), None);
                match self.reader.own.check(own).await {
                    Ok(()) if member => self,
                    Ok(()) => return Err(denied()),
                    Err(OwnAccessError::Unavailable) => {
                        return Err(Status::from_code(
                            503,
                            "Zeabur could not check its history permission.",
                        ));
                    }
                    Err(OwnAccessError::DisabledByAdmin) => {
                        if member && !self.can_read_service().await? {
                            return Ok(None);
                        }
                        *via = HistoryVia::ServiceProxy;
                        self
                    }
                }
            } else {
                self.whole().await?.0
            };
        target.audit.allowed = true;
        let page = Authorized {
            namespace,
            since: created(target.cluster, namespace).await?,
            target,
            question,
        };
        timeout(PAGE, Q::ask(&page))
            .await
            .map_err(|_elapsed| timed_out())?
            .map(Some)
    }

    pub(super) async fn whole(self) -> Result<ServiceGrant<'a>, Status> {
        if !self.can_read_service().await? {
            return Err(refused("services/proxy", &self.service.name));
        }
        self.audit.allowed = true;
        Ok(ServiceGrant(self))
    }

    async fn get(&self, path: &str) -> Result<String, Status> {
        client::get(
            self.cluster,
            self.service,
            self.direct,
            path,
            &self.audit.bytes,
        )
        .await
    }
}

impl<Q: Question> Authorized<'_, Q> {
    pub(super) const fn namespace(&self) -> &Namespace {
        self.namespace
    }

    /// When the project was created. No answer may hold anything from before.
    pub(super) const fn since(&self) -> Timestamp {
        self.since
    }

    pub(super) const fn question(&self) -> &Q {
        &self.question
    }

    pub(super) async fn get(&self, path: &str, encoded: &str) -> Result<String, Status> {
        self.target.get(&format!("{path}?{encoded}")).await
    }
}

impl ServiceGrant<'_> {
    pub(super) async fn get(&self, path: &str) -> Result<String, Status> {
        timeout(PAGE, self.0.get(path))
            .await
            .map_err(|_elapsed| timed_out())?
    }
}
