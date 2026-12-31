//! A [`Cluster`] that notes every call it passes on.
//!
//! The cost runs use it, and so do tests that must show a meaningful call was made or left out. It
//! can also lose the answer to the writes of one object, for tests of a write whose outcome is
//! unknown, and hold them back, for tests of what happens while an apply runs.
//!
//! The log names semantic calls (`namespace_objects shop`), not HTTP requests. One call can send
//! several requests and another none; the cost run counts the requests where the server sees them.
//!
//! It passes the port's answers on as they are, so its `DynamicObject`s and `Value`s are the
//! port's edge.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use k8s_openapi::api::core::v1::{Namespace, Pod};
use k8s_openapi::api::events::v1::Event;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
#[expect(
    clippy::disallowed_types,
    reason = "the cluster port carries objects of any kind as on the wire"
)]
use kube::api::DynamicObject;
use tokio::sync::Semaphore;
use zeabur_core::problem::{Denied, Status};
use zeabur_model::table::Table;

use crate::kind_schema::{GroupVersionKind, KindSchema};
use crate::objects::{AccessRules, ResourceRef, ServedResource};
use crate::port::{
    Answer, Cluster, ClusterError, ClusterEvents, ClusterPods, ClusterWorkloads, EachObject,
    ExecRequest, ExecSession, ExecStream, ExitStatus, Identity, IssuedToken, LogLines, LogOptions,
    NamespaceObjects, ObjectStates, RawList, ServicePort, WriteRequest, Written,
};

/// Wraps a [`Cluster`] and logs each call made through it; a clone shares the log.
#[derive(Debug, Clone)]
pub struct Recording<C> {
    inner: C,
    calls: Arc<Mutex<Vec<String>>>,
    lost: Option<String>,
    retry: Option<String>,
    held: Option<(String, Arc<Semaphore>)>,
    writes_left: Option<Arc<AtomicUsize>>,
}

impl<C> Recording<C> {
    /// Wraps `inner` with an empty log.
    pub fn new(inner: C) -> Self {
        Self {
            inner,
            calls: Arc::default(),
            lost: None,
            retry: None,
            held: None,
            writes_left: None,
        }
    }

    /// Sends each write (not a dry run) of the object `name` on, then loses its answer: the
    /// caller gets [`ClusterError::Transport`], as when the connection drops after the request.
    #[must_use]
    pub fn losing_answers_to(self, name: &str) -> Self {
        Self {
            lost: Some(name.to_owned()),
            ..self
        }
    }

    /// Repeat a stored write and return the second answer.
    #[must_use]
    pub fn retrying_writes_of(self, name: &str) -> Self {
        Self {
            retry: Some(name.to_owned()),
            ..self
        }
    }

    /// Sends each write (not a dry run) of the object `name` on only once `gate` has a permit for
    /// it.
    #[must_use]
    pub fn holding_writes_of(self, name: &str, gate: &Arc<Semaphore>) -> Self {
        Self {
            held: Some((name.to_owned(), Arc::clone(gate))),
            ..self
        }
    }

    /// Sends the first `count` writes (not dry runs) on. Those after them get a `500` and are not
    /// sent.
    #[must_use]
    pub fn stopping_after(self, count: usize) -> Self {
        Self {
            writes_left: Some(Arc::new(AtomicUsize::new(count))),
            ..self
        }
    }

    /// The calls so far, in the order they started.
    #[must_use]
    pub fn calls(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// How many times each distinct call was made.
    #[must_use]
    pub fn tally(&self) -> BTreeMap<String, usize> {
        let mut tally = BTreeMap::new();
        for call in self.calls() {
            *tally.entry(call).or_default() += 1;
        }
        tally
    }

    fn note(&self, call: String) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
    }
}

fn scoped(name: &str, resource: &ResourceRef, namespace: Option<&str>) -> String {
    format!("{name} {} {}", resource.key(), namespace.unwrap_or("*"))
}

impl<C: Cluster> Cluster for Recording<C> {
    fn whoami(&self) -> Answer<'_, Identity> {
        self.note("whoami".to_owned());
        self.inner.whoami()
    }

    fn namespaces(&self) -> Answer<'_, Vec<Namespace>> {
        self.note("namespaces".to_owned());
        self.inner.namespaces()
    }

    fn namespace_objects<'a>(&'a self, namespace: &'a str) -> Answer<'a, NamespaceObjects> {
        self.note(format!("namespace_objects {namespace}"));
        self.inner.namespace_objects(namespace)
    }

    fn namespace_workloads<'a>(&'a self, namespace: &'a str) -> Answer<'a, NamespaceObjects> {
        self.note(format!("namespace_workloads {namespace}"));
        self.inner.namespace_workloads(namespace)
    }

    fn version(&self) -> Answer<'_, String> {
        self.note("version".to_owned());
        self.inner.version()
    }

    fn kind_schema<'a>(&'a self, kind: &'a GroupVersionKind) -> Answer<'a, Option<KindSchema>> {
        self.note(format!("kind_schema {}", kind.kind));
        self.inner.kind_schema(kind)
    }

    fn readyz(&self) -> Answer<'_, String> {
        self.note("readyz".to_owned());
        self.inner.readyz()
    }

    fn kubeconfig_name(&self) -> Option<String> {
        self.inner.kubeconfig_name()
    }

    fn pod_logs<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        options: &'a LogOptions,
    ) -> Answer<'a, String> {
        self.note(format!("pod_logs {namespace}/{pod}"));
        self.inner.pod_logs(namespace, pod, options)
    }

    fn follow_pod_logs<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        options: &'a LogOptions,
    ) -> Answer<'a, LogLines> {
        self.note(format!("follow_pod_logs {namespace}/{pod}"));
        self.inner.follow_pod_logs(namespace, pod, options)
    }

    fn exec<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        request: &'a ExecRequest,
    ) -> Answer<'a, ExecSession> {
        self.note(format!("exec {namespace}/{pod}"));
        self.inner.exec(namespace, pod, request)
    }

    fn run<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        container: &'a str,
        command: &'a [String],
        input: &'a [u8],
    ) -> Answer<'a, ExitStatus> {
        self.note(format!("run {namespace}/{pod}"));
        self.inner.run(namespace, pod, container, command, input)
    }

    fn stream<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        container: &'a str,
        command: &'a [String],
    ) -> Answer<'a, ExecStream> {
        self.note(format!("stream {namespace}/{pod}"));
        self.inner.stream(namespace, pod, container, command)
    }

    fn port_forward<'a>(
        &'a self,
        namespace: &'a str,
        pod: &'a str,
        port: u16,
    ) -> Answer<'a, tokio::io::DuplexStream> {
        self.note(format!("port-forward {namespace}/{pod}:{port}"));
        self.inner.port_forward(namespace, pod, port)
    }

    fn reveal_versioned_secret<'a>(
        &'a self,
        namespace: &'a str,
        name: &'a str,
    ) -> Answer<'a, crate::port::RevealedSecret> {
        self.note(format!("reveal_secret {namespace}/{name}"));
        self.inner.reveal_versioned_secret(namespace, name)
    }

    fn request_token<'a>(
        &'a self,
        namespace: &'a str,
        name: &'a str,
        seconds: i64,
    ) -> Answer<'a, IssuedToken> {
        self.note(format!("request_token {namespace}/{name}"));
        self.inner.request_token(namespace, name, seconds)
    }

    fn cluster_pods(&self, limit: usize) -> Answer<'_, ClusterPods> {
        self.note("cluster_pods".to_owned());
        self.inner.cluster_pods(limit)
    }

    fn node_pods<'a>(&'a self, node: &'a str) -> Answer<'a, Vec<Pod>> {
        self.note(format!("node_pods {node}"));
        self.inner.node_pods(node)
    }

    fn cluster_workloads<'a>(
        &'a self,
        resource: &'a ResourceRef,
        limit: usize,
    ) -> Answer<'a, Option<ClusterWorkloads>> {
        self.note(format!("cluster_workloads {}", resource.key()));
        self.inner.cluster_workloads(resource, limit)
    }

    fn list_each<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
        limit: usize,
        each: &'a mut EachObject<'a>,
    ) -> Answer<'a, Option<bool>> {
        self.note(scoped("list_each", resource, namespace));
        self.inner.list_each(resource, namespace, limit, each)
    }

    fn cluster_events(&self, limit: usize) -> Answer<'_, ClusterEvents> {
        self.note("cluster_events".to_owned());
        self.inner.cluster_events(limit)
    }

    fn serves<'a>(&'a self, group_version: &'a str) -> Answer<'a, Option<bool>> {
        self.note(format!("serves {group_version}"));
        self.inner.serves(group_version)
    }

    fn served_resources(&self) -> Answer<'_, Vec<ServedResource>> {
        self.note("served_resources".to_owned());
        self.inner.served_resources()
    }

    /// Edge: passes the port's answer on, of any kind.
    #[expect(
        clippy::disallowed_types,
        reason = "passes the port's answer on, of any kind"
    )]
    fn list_objects<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
    ) -> Answer<'a, Option<Vec<DynamicObject>>> {
        self.note(scoped("list_objects", resource, namespace));
        self.inner.list_objects(resource, namespace)
    }

    fn list_table<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
    ) -> Answer<'a, Option<Table>> {
        self.note(scoped("list_table", resource, namespace));
        self.inner.list_table(resource, namespace)
    }

    fn list_metadata<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
    ) -> Answer<'a, Option<Vec<ObjectMeta>>> {
        self.note(scoped("list_metadata", resource, namespace));
        self.inner.list_metadata(resource, namespace)
    }

    fn named_metadata<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
        name: &'a str,
    ) -> Answer<'a, Vec<ObjectMeta>> {
        self.note(scoped("named_metadata", resource, namespace));
        self.inner.named_metadata(resource, namespace, name)
    }

    fn list_served_metadata<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: &'a str,
    ) -> Answer<'a, Option<Vec<ObjectMeta>>> {
        self.note(scoped("list_served_metadata", resource, Some(namespace)));
        self.inner.list_served_metadata(resource, namespace)
    }

    fn access_rules<'a>(&'a self, namespace: &'a str) -> Answer<'a, AccessRules> {
        self.note(format!("access_rules {namespace}"));
        self.inner.access_rules(namespace)
    }

    fn review_access<'a>(&'a self, request: &'a Denied) -> Answer<'a, bool> {
        self.note("review_access".to_owned());
        self.inner.review_access(request)
    }

    fn review_access_of<'a>(&'a self, who: &'a Identity, request: &'a Denied) -> Answer<'a, bool> {
        self.note(format!("review_access_of {}", who.username));
        self.inner.review_access_of(who, request)
    }

    fn list_raw<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
    ) -> Answer<'a, RawList> {
        self.note(scoped("list", resource, namespace));
        self.inner.list_raw(resource, namespace)
    }

    fn list_raw_labelled<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
        key: &'a str,
        value: &'a str,
    ) -> Answer<'a, RawList> {
        self.note(scoped("list_raw_labelled", resource, namespace));
        self.inner
            .list_raw_labelled(resource, namespace, key, value)
    }

    fn list_labelled<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
        key: &'a str,
        value: &'a str,
    ) -> Answer<'a, Vec<ObjectMeta>> {
        self.note(scoped("list_labelled", resource, namespace));
        self.inner.list_labelled(resource, namespace, key, value)
    }

    fn list_events<'a>(&'a self, namespace: &'a str, fields: &'a str) -> Answer<'a, Vec<Event>> {
        self.note(format!("list_events {namespace} {fields}"));
        self.inner.list_events(namespace, fields)
    }

    /// Edge: passes the port's answer on, of any kind.
    #[expect(
        clippy::disallowed_types,
        reason = "passes the port's answer on, of any kind"
    )]
    fn get_object<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
        name: &'a str,
    ) -> Answer<'a, Option<DynamicObject>> {
        self.note(format!(
            "{} {name}",
            scoped("get_object", resource, namespace)
        ));
        self.inner.get_object(resource, namespace, name)
    }

    fn watch_object<'a>(
        &'a self,
        resource: &'a ResourceRef,
        namespace: Option<&'a str>,
        name: &'a str,
        timeout: std::time::Duration,
    ) -> ObjectStates<'a> {
        self.note(format!(
            "{} {name}",
            scoped("watch_object", resource, namespace)
        ));
        self.inner.watch_object(resource, namespace, name, timeout)
    }

    fn write<'a>(&'a self, request: &'a WriteRequest) -> Answer<'a, Written> {
        self.note(format!("write {}", request.target.name));
        if request.dry_run {
            return self.inner.write(request);
        }
        let stopped = self.writes_left.as_ref().is_some_and(|left| {
            left.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                .is_err()
        });
        if stopped {
            let status = Status::new(500, "InternalError", "etcd is slow");
            return Box::pin(async { Err(ClusterError::Status(status)) });
        }
        let name = request.target.name.as_str();
        let lost = self.lost.as_deref() == Some(name);
        Box::pin(async move {
            if let Some((held, gate)) = &self.held
                && held == name
            {
                let permit = gate
                    .acquire()
                    .await
                    .map_err(|e| ClusterError::Transport(e.to_string()))?;
                permit.forget();
            }
            let answer = self.inner.write(request).await?;
            if self.retry.as_deref() == Some(name) {
                return self.inner.write(request).await;
            }
            if !lost {
                return Ok(answer);
            }
            Err(ClusterError::Transport(
                "the connection closed before the answer".to_owned(),
            ))
        })
    }

    fn proxy_get<'a>(
        &'a self,
        service: &'a ServicePort,
        path_and_query: &'a str,
    ) -> Answer<'a, String> {
        self.note(format!("proxy_get {service}"));
        self.inner.proxy_get(service, path_and_query)
    }
}
