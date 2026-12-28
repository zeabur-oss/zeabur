//! Project history and reads that require access to the whole Service.

mod access;
mod logs;
mod metrics;
mod store;

use std::sync::Arc;

use access::{Audit, ServiceGrant, Target};
pub use access::{Read, ServiceHttp, StoreHttp};
pub(crate) use logs::{Lines, RequestList, StatusClass};
pub(crate) use metrics::{Charts, Measurements, OverTime, Timeline, Uptime, Usage};
use serde::Serialize;
pub(crate) use store::Disks;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_kube::Cluster;
use zeabur_modules::prometheus_api::{Namespace, PrometheusSample};

use crate::settings::store::{Store, Stored};
use crate::settings::{SettingSource, Settings, metrics_store};

/// The store a history came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HistorySource {
    /// Its Service port, `namespace/name:port`.
    pub service: String,
    /// The right used for this read.
    pub via: HistoryVia,
}

/// How the store was read. An open set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum HistoryVia {
    /// As a member of this project.
    ProjectMember,
    /// With access to the whole Service.
    ServiceProxy,
}

/// Why the read returned no history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum HistoryUnavailable {
    /// An administrator turned off project history.
    DisabledByAdmin,
    /// The person lacks permission.
    Denied,
    /// The check or store did not answer.
    Unavailable,
    /// The read succeeded without matching data.
    Empty,
}

impl HistoryUnavailable {
    pub(crate) fn reason(off: Option<Self>, error: Option<&Status>, empty: bool) -> Option<Self> {
        match error {
            Some(status) if status.is_refusal() => Some(Self::Denied),
            Some(_) => Some(Self::Unavailable),
            None => off.or_else(|| empty.then_some(Self::Empty)),
        }
    }

    pub(crate) fn listed<T>(off: Option<Self>, list: &zeabur_model::Listed<T>) -> Option<Self> {
        match list {
            zeabur_model::Listed::Items(items) => Self::reason(off, None, items.is_empty()),
            zeabur_model::Listed::Error(error) => Self::reason(off, Some(error), false),
        }
    }
}

pub(crate) struct Page<T> {
    pub source: HistorySource,
    pub unavailable: Option<HistoryUnavailable>,
    pub answer: Result<T, Status>,
    pub errors: Vec<Status>,
}

/// Reads the stores after the check that each read needs.
#[derive(Debug, Clone)]
pub struct Reader {
    settings: Arc<Settings>,
    http: Option<StoreHttp>,
    own: Arc<crate::access::OwnAccess>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Right {
    Metrics,
    Logs,
}

impl Right {
    const fn resource(self) -> &'static str {
        match self {
            Self::Metrics => "metrics",
            Self::Logs => "logs",
        }
    }
}

mod questions {
    use super::access::Authorized;
    use super::{Right, Status};

    pub(crate) trait Question: Sized + Send + Sync {
        type Output: Default + Send;
        const NAME: &'static str;
        const RIGHT: Right;
        fn ask(
            page: &Authorized<'_, Self>,
        ) -> impl Future<Output = Result<Self::Output, Status>> + Send;
    }
}
use questions::Question;

impl Reader {
    pub(crate) const fn new(
        settings: Arc<Settings>,
        http: Option<StoreHttp>,
        own: Arc<crate::access::OwnAccess>,
    ) -> Self {
        Self {
            settings,
            http,
            own,
        }
    }

    pub(crate) async fn read<Q: Question>(
        &self,
        cluster: &dyn Cluster,
        project: &Namespace,
        question: Q,
    ) -> Page<Q::Output> {
        let mut audit = Audit::new(project.as_str(), Q::NAME);
        let store = match Q::RIGHT {
            Right::Metrics => metrics_store(cluster, &self.settings).await,
            Right::Logs => Store {
                service: self.settings.logs_store.clone(),
                source: SettingSource::Default,
                stored: Stored::default(),
            },
        };
        let mut source = HistorySource {
            service: store.service.to_string(),
            via: HistoryVia::ServiceProxy,
        };
        let result = match self.target(cluster, &store, &mut audit).await {
            Ok(target) => target.project(project, question, &mut source.via).await,
            Err(status) => Err(status),
        };
        let (answer, unavailable) = match result {
            Ok(Some(value)) => (Ok(value), None),
            Ok(None) => (
                Ok(Q::Output::default()),
                Some(HistoryUnavailable::DisabledByAdmin),
            ),
            Err(status) => (Err(status), None),
        };
        Page {
            source,
            answer,
            unavailable,
            errors: store.stored.errors.into_iter().collect(),
        }
    }

    pub(crate) async fn probe(&self, cluster: &dyn Cluster, store: &Store) -> Option<Status> {
        let mut audit = Audit::new("", "probe");
        match self.whole(cluster, store, &mut audit).await {
            Ok(grant) => store::probe(&grant).await,
            Err(status) => Some(status),
        }
    }

    pub(crate) async fn disks(
        &self,
        cluster: &dyn Cluster,
        store: &Store,
        question: Disks,
    ) -> Result<Vec<PrometheusSample>, Status> {
        let mut audit = match &question {
            Disks::Nodes => Audit::new("", "node-disks"),
            Disks::Volumes(namespace) => {
                Audit::new(namespace.as_ref().map_or("", Namespace::as_str), "volumes")
            }
        };
        let grant = self.whole(cluster, store, &mut audit).await?;
        store::disks(&grant, question).await
    }

    async fn whole<'a>(
        &'a self,
        cluster: &'a dyn Cluster,
        store: &'a Store,
        audit: &'a mut Audit,
    ) -> Result<ServiceGrant<'a>, Status> {
        self.target(cluster, store, audit).await?.whole().await
    }

    async fn target<'a>(
        &'a self,
        cluster: &'a dyn Cluster,
        store: &'a Store,
        audit: &'a mut Audit,
    ) -> Result<Target<'a>, Status> {
        audit.identify(cluster).await;
        Target::new(
            cluster,
            &store.service,
            self,
            store.source == SettingSource::Default,
            audit,
        )
    }
}
