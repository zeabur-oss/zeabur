//! One exchange with the selected Service.

use std::sync::atomic::{AtomicUsize, Ordering};

use zeabur_core::problem::{Status, StatusDetails};
use zeabur_kube::{Cluster, ClusterError, ServicePort};

use super::direct::{MAX_BODY, Read, StoreHttp};

/// What a kube-apiserver error says of the store: `404` when there is none, a refusal with the
/// right it needs, else that it did not answer.
fn failure(service: &ServicePort, error: ClusterError) -> Status {
    match error {
        ClusterError::Status(status) if status.is_refusal() => proxy_refusal(service, &status),
        ClusterError::Status(status) => status,
        ClusterError::Transport(message) | ClusterError::Decode(message) => {
            Status::from_code(503, message)
        }
        // A store whose Service name no object can have: there is no such store.
        ClusterError::InvalidName(message) => Status::from_code(404, message),
    }
}

/// A refused proxy read, naming the Service.
fn proxy_refusal(service: &ServicePort, status: &Status) -> Status {
    let details = StatusDetails {
        name: service.name.clone(),
        kind: "services/proxy".to_owned(),
        ..status.details.as_deref().cloned().unwrap_or_default()
    };
    status.clone().with_details(details)
}

pub(super) async fn get(
    cluster: &dyn Cluster,
    service: &ServicePort,
    direct: Option<(&StoreHttp, u16)>,
    path_and_query: &str,
    bytes: &AtomicUsize,
) -> Result<String, Status> {
    let answer = match direct {
        Some((direct, port)) => direct.0.get(service, port, path_and_query).await,
        None => {
            let body = cluster
                .proxy_get(service, path_and_query)
                .await
                .map_err(|error| failure(service, error))?;
            Read::Answer(200, body.into_bytes())
        }
    };
    if let Read::Answer(_, body) = &answer {
        bytes.fetch_add(body.len(), Ordering::Relaxed);
        if body.len() > MAX_BODY {
            return Err(Status::from_code(502, "The answer exceeds 16 MiB."));
        }
    }
    match answer {
        Read::Answer(200..=299, body) => {
            String::from_utf8(body).map_err(|error| Status::from_code(502, error.to_string()))
        }
        // As through the proxy: a store that has no such path is not the API's.
        Read::Answer(status, body) => Err(Status::from_code(
            match status {
                400 | 404 => status,
                _ => 502,
            },
            format!(
                "The store answered {status}: {}",
                String::from_utf8_lossy(&body)
                    .chars()
                    .take(200)
                    .collect::<String>()
            ),
        )),
        Read::NoService(message) => Err(Status::from_code(404, message)),
        Read::Failed(message) => Err(Status::from_code(503, message)),
    }
}
