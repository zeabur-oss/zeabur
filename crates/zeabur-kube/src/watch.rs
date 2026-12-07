//! Following one object as the person with kube-runtime's [`watch_object`]: a LIST, then a watch
//! from the list's `resourceVersion` with bookmarks, and a new LIST when kube-apiserver answers
//! `410 Gone` ("Efficient detection of changes" [k8s-watch]).
//!
//! [k8s-watch]: https://kubernetes.io/docs/reference/using-api/api-concepts/#efficient-detection-of-changes

use std::future;
use std::time::Duration;

use futures_util::StreamExt as _;
use kube::api::{Api, DynamicObject};
use kube::runtime::watcher::{self, watch_object};

use crate::objects::ResourceRef;
use crate::port::{ClusterError, ObjectStates};
use crate::secrets;

/// `410 Gone`: the `resourceVersion` is older than kube-apiserver's watch history.
const GONE: u16 = 410;

/// The object `name` of `resource` in `namespace`, as [`crate::Cluster::watch_object`] says.
pub(crate) fn object(
    client: &kube::Client,
    resource: &ResourceRef,
    namespace: Option<&str>,
    name: &str,
    timeout: Duration,
) -> ObjectStates<'static> {
    let api_resource = resource.api_resource();
    let api = namespace.map_or_else(
        || Api::all_with(client.clone(), &api_resource),
        |namespace| Api::namespaced_with(client.clone(), namespace, &api_resource),
    );
    let secret = resource.is_secret();
    watch_object(api, name)
        // The watcher lists again after a `410 Gone`; it reports one first.
        .filter(|state| {
            future::ready(!matches!(state, Err(watcher::Error::WatchError(s)) if s.code == GONE))
        })
        // The watcher retries every other error; the stream ends at the first.
        .scan(false, |failed, state| {
            if *failed {
                return future::ready(None);
            }
            *failed = state.is_err();
            future::ready(Some(state))
        })
        .map(move |state| match state {
            Ok(object) => object.map(|o| hidden(secret, o)).transpose(),
            Err(error) => Err(failed(error)),
        })
        // The deadline bounds every request, a LIST or a watch that stalls before it answers
        // included.
        .take_until(tokio::time::sleep(timeout))
        .boxed()
}

fn failed(error: watcher::Error) -> ClusterError {
    match error {
        watcher::Error::InitialListFailed(e)
        | watcher::Error::WatchStartFailed(e)
        | watcher::Error::WatchFailed(e) => e.into(),
        watcher::Error::WatchError(status) => kube::Error::Api(status).into(),
        watcher::Error::NoResourceVersion => {
            ClusterError::Decode("a list or watch event without a resourceVersion".to_owned())
        }
    }
}

/// `object` without a Secret's values ([`crate::objects`]).
///
/// Edge: `object` is of any kind; only a Secret changes.
#[expect(
    clippy::disallowed_types,
    reason = "`object` is of any kind; only a Secret changes"
)]
fn hidden(secret: bool, object: DynamicObject) -> Result<DynamicObject, ClusterError> {
    if !secret {
        return Ok(object);
    }
    let body = serde_json::to_vec(&object).map_err(|e| ClusterError::Decode(e.to_string()))?;
    secrets::one(&body)
}
