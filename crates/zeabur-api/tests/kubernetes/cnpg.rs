//! Stand-ins for CloudNativePG's CRDs where it is not installed (the bare profile), made and
//! deleted with the sandbox. The tests that make them run one at a time (`.config/nextest.toml`),
//! so one test does not delete another's.

use std::time::Duration;

use kube::api::{Api, DynamicObject, PostParams};
use kube::core::GroupVersionKind;
use kube::discovery::ApiResource;
use serde_json::json;
use zeabur_kube::k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use zeabur_test_support::sandbox::Sandbox;
use zeabur_test_support::wait::until;

use crate::waits::served;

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
        until(
            &format!("room for the CRD {name}"),
            Duration::from_secs(120),
            async || match crds.get_opt(&name).await.unwrap() {
                Some(crd) if crd.metadata.deletion_timestamp.is_some() => Err("still terminating"),
                Some(_) => Ok(()),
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
                    Ok(())
                }
            },
        )
        .await;
        // kube-apiserver serves custom resources from its CRD cache, which can still hold an
        // earlier test's terminating CRD of the same name, and discovery can still list that
        // CRD. The establishing controller reads that cache, so once this CRD is Established,
        // the cache holds it; discovery follows it after that.
        until(
            &format!("the CRD {name} to be established"),
            Duration::from_secs(60),
            async || {
                let conditions = crds
                    .get(&name)
                    .await
                    .unwrap()
                    .status
                    .and_then(|status| status.conditions)
                    .unwrap_or_default();
                if conditions
                    .iter()
                    .any(|c| c.type_ == "Established" && c.status == "True")
                {
                    Ok(())
                } else {
                    Err(format!("{conditions:?}"))
                }
            },
        )
        .await;
        served(&admin, GROUP, &plural).await;
    }
}
