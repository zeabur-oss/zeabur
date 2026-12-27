//! Reads that require access to the store's Service.
use serde::Deserialize;
use zeabur_core::problem::Status;
use zeabur_modules::prometheus_api::{self, Namespace, PrometheusSample, QUERY};

use super::access::ServiceGrant;

pub(crate) enum Disks {
    Nodes,
    Volumes(Option<Namespace>),
}

#[derive(Deserialize)]
struct ProbeAnswer {
    status: String,
}

/// Why the store does not answer as the Prometheus HTTP API; `None` when it does.
pub(super) async fn probe(grant: &ServiceGrant<'_>) -> Option<Status> {
    match grant.get(prometheus_api::PROMETHEUS_HTTP.probe).await {
        Ok(body)
            if serde_json::from_str::<ProbeAnswer>(&body).is_ok_and(|a| a.status == "success") =>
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

pub(super) async fn disks(
    grant: &ServiceGrant<'_>,
    question: Disks,
) -> Result<Vec<PrometheusSample>, Status> {
    let promql = match question {
        Disks::Nodes => prometheus_api::NODE_FILESYSTEMS.to_owned(),
        Disks::Volumes(namespace) => prometheus_api::volume_query(namespace.as_ref()),
    };
    let encoded = form_urlencoded::Serializer::new(String::new())
        .append_pair("query", &promql)
        .finish();
    let body = grant.get(&format!("{QUERY}?{encoded}")).await?;
    let answer = serde_json::from_str(&body).map_err(|e| Status::from_code(502, e.to_string()))?;
    prometheus_api::samples(&answer).map_err(|e| Status::from_code(502, e.message))
}
