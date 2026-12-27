//! Only a SelfSubjectAccessReview as the person can grant a read.
//! <https://kubernetes.io/docs/reference/access-authn-authz/authorization/#checking-api-access>

mod client;
mod direct;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub use direct::{Read, ServiceHttp, StoreHttp};
use tokio::time::timeout;
use zeabur_core::problem::{Denied, Status};
use zeabur_kube::{Cluster, ServicePort};
use zeabur_modules::prometheus_api::Namespace;

use super::{HistoryVia, Question, Right};

const REVIEW: Duration = Duration::from_secs(5);
const PAGE: Duration = Duration::from_secs(30);
const GROUP: &str = "proxy.zeabur.com";

pub(super) struct Audit {
    started: Instant,
    user: String,
    project: String,
    question: &'static str,
    allowed: bool,
    bytes: AtomicUsize,
}

impl Audit {
    pub(super) fn new(project: &str, question: &'static str) -> Self {
        Self {
            started: Instant::now(),
            user: "unknown".to_owned(),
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
            self.user = who.username;
        }
    }
}

impl Drop for Audit {
    fn drop(&mut self) {
        tracing::info!(target: "audit", user = ?self.user, project = ?self.project,
            question = self.question, allowed = self.allowed, bytes = self.bytes.load(Ordering::Relaxed),
            duration_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX));
    }
}

pub(super) struct Target<'a> {
    cluster: &'a dyn Cluster,
    service: &'a ServicePort,
    direct: Option<(&'a StoreHttp, u16)>,
    enabled: bool,
    audit: &'a mut Audit,
}

struct Grant<'a> {
    namespace: &'a Namespace,
    right: Right,
    target: Target<'a>,
}

pub(crate) struct Authorized<'a, Q> {
    grant: Grant<'a>,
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

async fn review(cluster: &dyn Cluster, request: &Denied) -> Result<bool, ()> {
    match timeout(REVIEW, cluster.review_access(request)).await {
        Ok(Ok(allowed)) => Ok(allowed),
        _ => Err(()),
    }
}

fn timed_out() -> Status {
    Status::from_code(503, "The store did not answer in time.")
}

impl<'a> Target<'a> {
    pub(super) fn new(
        cluster: &'a dyn Cluster,
        service: &'a ServicePort,
        http: Option<&'a StoreHttp>,
        default: bool,
        enabled: bool,
        audit: &'a mut Audit,
    ) -> Self {
        let direct = http.filter(|_| default).zip(service.port.parse().ok());
        Self {
            cluster,
            service,
            direct,
            enabled: enabled || http.is_none(),
            audit,
        }
    }

    /// The proxy path names the Service and port together.
    /// <https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/endpoints/request/requestinfo.go>
    async fn service(self) -> Result<Option<ServiceGrant<'a>>, Status> {
        let name = format!("{}:{}", self.service.name, self.service.port);
        let right = Denied::new(
            "get",
            "",
            "services/proxy",
            Some(&self.service.namespace),
            Some(&name),
        );
        match review(self.cluster, &right).await {
            Ok(true) => Ok(Some(ServiceGrant(self))),
            Ok(false) => Ok(None),
            Err(()) => Err(refused("services/proxy", &self.service.name)),
        }
    }

    pub(super) async fn project<Q: Question>(
        self,
        namespace: &'a Namespace,
        question: Q,
        via: &mut HistoryVia,
    ) -> Result<Option<Q::Output>, Status> {
        let resource = Q::RIGHT.resource();
        let project = namespace.as_str();
        let member = self.direct.is_some() && self.enabled;
        let denial = || refused(&format!("{resource}.{GROUP}"), project);
        let allowed = if member {
            *via = HistoryVia::ProjectMember;
            let right = Denied::new("get", GROUP, resource, Some(project), None);
            review(self.cluster, &right).await.map_err(|()| denial())?
        } else {
            false
        };
        let target = if allowed {
            self
        } else {
            let service = self.service;
            let enabled = self.enabled;
            match self.service().await {
                Ok(Some(grant)) => {
                    *via = HistoryVia::ServiceProxy;
                    grant.0
                }
                Ok(None) if !enabled => return Ok(None),
                Ok(None) | Err(_) if member => return Err(denial()),
                Ok(None) => return Err(refused("services/proxy", &service.name)),
                Err(error) => return Err(error),
            }
        };
        target.audit.allowed = true;
        let grant = Grant {
            namespace,
            right: Q::RIGHT,
            target,
        };
        let page = Authorized::new(namespace, question, grant)?;
        timeout(PAGE, Q::ask(&page))
            .await
            .map_err(|_| timed_out())?
            .map(Some)
    }

    pub(super) async fn whole(self) -> Result<ServiceGrant<'a>, Status> {
        let service = self.service;
        let grant = self
            .service()
            .await?
            .ok_or_else(|| refused("services/proxy", &service.name))?;
        grant.0.audit.allowed = true;
        Ok(grant)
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

impl<'a, Q: Question> Authorized<'a, Q> {
    fn new(namespace: &Namespace, question: Q, grant: Grant<'a>) -> Result<Self, Status> {
        if grant.namespace != namespace || grant.right != Q::RIGHT {
            return Err(refused(Q::RIGHT.resource(), namespace.as_str()));
        }
        Ok(Self { question, grant })
    }

    pub(super) fn namespace(&self) -> &Namespace {
        self.grant.namespace
    }

    pub(super) fn question(&self) -> &Q {
        &self.question
    }

    pub(super) async fn get(&self, path: &str, encoded: &str) -> Result<String, Status> {
        self.grant.target.get(&format!("{path}?{encoded}")).await
    }
}

impl ServiceGrant<'_> {
    pub(super) async fn get(&self, path: &str) -> Result<String, Status> {
        timeout(PAGE, self.0.get(path))
            .await
            .map_err(|_| timed_out())?
    }
}
