//! Reads that require access to the store's Service.
use serde::Deserialize;
use zeabur_core::problem::Status;
use zeabur_kube::Cluster;
use zeabur_modules::prometheus_api::{self, Namespace, PrometheusSample, QUERY};

use super::access::ServiceGrant;
use super::{Audit, Reader, Store};

pub(crate) enum Disks {
    Nodes,
    Volumes(Option<Namespace>),
}

#[derive(Deserialize)]
struct ProbeAnswer {
    status: String,
}

impl Reader {
    pub(crate) async fn probe(&self, cluster: &dyn Cluster, store: &Store) -> Option<Status> {
        let mut audit = Audit::new("", "probe");
        let grant = match self.target(cluster, store, &mut audit).await {
            Ok(target) => target.whole().await,
            Err(status) => Err(status),
        };
        let grant = match grant {
            Ok(grant) => grant,
            Err(status) => return Some(status),
        };
        match grant.get(prometheus_api::PROMETHEUS_HTTP.probe).await {
            Ok(body)
                if serde_json::from_str::<ProbeAnswer>(&body)
                    .is_ok_and(|a| a.status == "success") =>
            {
                None
            }
            Ok(_) => Some(Status::from_code(
                502,
                "The Service answered, but not as the Prometheus HTTP API.",
            )),
            Err(error) => Some(error),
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
        let grant = self
            .target(cluster, store, &mut audit)
            .await?
            .whole()
            .await?;
        grant.disks(question).await
    }
}

impl ServiceGrant<'_> {
    async fn disks(&self, question: Disks) -> Result<Vec<PrometheusSample>, Status> {
        let promql = match question {
            Disks::Nodes => prometheus_api::NODE_FILESYSTEMS.to_owned(),
            Disks::Volumes(namespace) => prometheus_api::volume_query(namespace.as_ref()),
        };
        let encoded = form_urlencoded::Serializer::new(String::new())
            .append_pair("query", &promql)
            .finish();
        let body = self.get(&format!("{QUERY}?{encoded}")).await?;
        let answer =
            serde_json::from_str(&body).map_err(|e| Status::from_code(502, e.to_string()))?;
        prometheus_api::samples(&answer).map_err(|e| Status::from_code(502, e.message))
    }
}
