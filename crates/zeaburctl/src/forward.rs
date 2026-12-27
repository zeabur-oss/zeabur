//! A port-forward from this computer to a Service that only the cluster reaches, such as the
//! registry `zot.zot.svc:5000` or a database. It goes through kube-apiserver with the person's
//! own rights (`pods/portforward`), as `kubectl port-forward` does ([`zeabur_kube::forward`]).

use std::net::Ipv4Addr;
use std::sync::Arc;

pub(crate) use zeabur_api::settings::ServiceAddress;
use zeabur_kube::forward::{PodPort, ready_pod};
use zeabur_kube::{Cluster, UserClient};

use crate::output;

/// Listens on loopback port `local` (any free port for 0) and forwards each connection to a
/// ready pod of `service`. Gives the port.
pub(crate) async fn start(
    client: UserClient,
    service: &ServiceAddress,
    local: u16,
) -> Result<u16, String> {
    let target = ready_pod(&client, &service.namespace, &service.name, service.port)
        .await
        .map_err(|e| {
            format!(
                "Cannot forward a port to {service}: {e}. This needs `get services`, `list endpointslices` and `get` and `create` on `pods/portforward` in {}.",
                service.namespace
            )
        })?;
    may_forward(&client, &target, service).await?;
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, local))
        .await
        .map_err(|e| format!("Cannot listen on 127.0.0.1:{local}: {e}."))?;
    let local = listener.local_addr().map_err(|e| e.to_string())?.port();
    let client: Arc<dyn Cluster> = Arc::new(client);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let (client, target) = (Arc::clone(&client), target.clone());
            tokio::spawn(async move {
                let PodPort {
                    namespace,
                    pod,
                    port,
                } = &target;
                match client.port_forward(namespace, pod, *port).await {
                    Ok(mut stream) => {
                        drop(tokio::io::copy_bidirectional(&mut socket, &mut stream).await);
                    }
                    Err(error) => {
                        output::error(&format!("The port-forward to {pod} failed: {error}"));
                    }
                }
            });
        }
    });
    Ok(local)
}

/// Asks kube-apiserver whether the kubeconfig may forward a port to `target`, so a missing right
/// is told at the start and not as a refused connection later.
async fn may_forward(
    client: &UserClient,
    target: &PodPort,
    service: &ServiceAddress,
) -> Result<(), String> {
    // When the question cannot be asked, the forward tries and tells what it gets.
    for right in target.rights() {
        if matches!(client.review_access(&right).await, Ok(false)) {
            return Err(format!(
                "Your kubeconfig is not allowed to forward a port to {service}: it needs `get` and `create` on `pods/portforward` in the namespace {}.",
                service.namespace
            ));
        }
    }
    Ok(())
}
