//! Stand-ins for CloudNativePG's CRDs where it is not installed (the bare profile), made and
//! deleted with the sandbox. The tests that make them run one at a time (`.config/nextest.toml`),
//! so one test does not delete another's.

use std::time::Duration;

use kube::api::{Api, DeleteParams, DynamicObject, PostParams};
use kube::core::GroupVersionKind;
use kube::discovery::ApiResource;
use serde_json::json;
use zeabur_kube::k8s_openapi::api::core::v1::ConfigMap;
use zeabur_kube::k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use zeabur_test_support::sandbox::{Sandbox, create};

pub(crate) const GROUP: &str = "postgresql.cnpg.io";

/// The namespace's objects of CloudNativePG's `kind`, as the admin.
pub(crate) fn objects(sandbox: &Sandbox, kind: &str) -> Api<DynamicObject> {
    Api::namespaced_with(
        sandbox.admin().clone(),
        sandbox.namespace(),
        &ApiResource::from_gvk(&GroupVersionKind::gvk(GROUP, "v1", kind)),
    )
}

/// Makes a stand-in CRD for each of CloudNativePG's `kinds` the cluster does not serve, once one
/// an earlier test left terminating is gone.
pub(crate) async fn stand_ins(sandbox: &Sandbox, kinds: &[&str]) {
    let admin = sandbox.admin().clone();
    let crds = Api::<CustomResourceDefinition>::all(admin.clone());
    for kind in kinds {
        let plural = format!("{}s", kind.to_lowercase());
        let name = format!("{plural}.{GROUP}");
        let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
        loop {
            match crds.get_opt(&name).await.unwrap() {
                Some(crd) if crd.metadata.deletion_timestamp.is_some() => {}
                Some(_) => break,
                None => {
                    let crd: CustomResourceDefinition = serde_json::from_value(json!({
                        "metadata": {"name": name},
                        "spec": {"group": GROUP, "scope": "Namespaced",
                                 "names": {"plural": plural, "singular": kind.to_lowercase(),
                                           "kind": kind},
                                 "versions": [{"name": "v1", "served": true, "storage": true,
                                     "schema": {"openAPIV3Schema": {"type": "object",
                                         "x-kubernetes-preserve-unknown-fields": true}}}]}
                    }))
                    .unwrap();
                    sandbox.delete_crd(&name);
                    crds.create(&PostParams::default(), &crd).await.unwrap();
                    break;
                }
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the CRD {name} is still terminating"
            );
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        // kube-apiserver serves custom resources from its CRD cache, which can still hold an
        // earlier test's terminating CRD of the same name, and discovery can still list that
        // CRD. The establishing controller reads that cache, so once this CRD is Established,
        // the cache holds it; discovery follows it after that.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
        while !crds.get(&name).await.unwrap().status.is_some_and(|status| {
            status
                .conditions
                .unwrap_or_default()
                .iter()
                .any(|condition| condition.type_ == "Established" && condition.status == "True")
        }) {
            assert!(
                tokio::time::Instant::now() < deadline,
                "the stand-in CRD {name} is not established"
            );
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        while !admin
            .list_api_group_resources(&format!("{GROUP}/v1"))
            .await
            .is_ok_and(|list| list.resources.iter().any(|r| r.name == plural))
        {
            assert!(
                tokio::time::Instant::now() < deadline,
                "the stand-in CRD {name} is not served"
            );
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
}

/// Waits until the garbage collector carries out a foreground deletion of a `kind` object.
///
/// kube-controller-manager's garbage collector sees a resource through its own informer, which it
/// starts when its discovery sync (`Sync` in `pkg/controller/garbagecollector`, 30 s after the
/// last one ended) lists the resource. Until that informer has a stand-in made a moment ago, a
/// foreground deletion of it stays held: on a 4-CPU VM, for up to about 50 s. A probe object with a
/// dependent that blocks its deletion is deleted in the foreground; it is gone once the collector
/// has deleted that dependent.
pub(crate) async fn collected(sandbox: &Sandbox, kind: &str) {
    let probes = objects(sandbox, kind);
    let probe: DynamicObject = serde_json::from_value(json!({
        "apiVersion": format!("{GROUP}/v1"), "kind": kind,
        "metadata": {"name": "gc-probe"}, "spec": {}
    }))
    .unwrap();
    let probe = probes.create(&PostParams::default(), &probe).await.unwrap();
    create(
        &sandbox.admin_api::<ConfigMap>(),
        json!({"metadata": {"name": "gc-probe", "ownerReferences": [{
            "apiVersion": format!("{GROUP}/v1"), "kind": kind, "name": "gc-probe",
            "uid": probe.metadata.uid, "blockOwnerDeletion": true}]}}),
    )
    .await;
    probes
        .delete("gc-probe", &DeleteParams::foreground())
        .await
        .unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    while probes.get_opt("gc-probe").await.unwrap().is_some() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the garbage collector does not collect {kind} objects"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}
