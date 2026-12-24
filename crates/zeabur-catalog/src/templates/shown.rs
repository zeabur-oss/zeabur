//! What a person knows an install by: the workload that carries its name, and how to sign in.

#![expect(
    clippy::disallowed_types,
    reason = "templates render objects of any kind"
)]

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use zeabur_kube::k8s_openapi::api::core::v1::{PodTemplateSpec, Service};
use zeabur_kube::k8s_openapi::api::networking::v1::Ingress;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_model::{WorkloadKind, WorkloadRef};

use super::{SecretKey, Template};

/// A Deployment, StatefulSet or DaemonSet, as far as a Service selects its pods.
#[derive(Deserialize)]
struct Workload {
    kind: WorkloadKind,
    metadata: ObjectMeta,
    spec: WorkloadSpec,
}

#[derive(Deserialize)]
struct WorkloadSpec {
    template: PodTemplateSpec,
}

impl Workload {
    fn read(object: &Value) -> Option<Self> {
        Self::deserialize(object)
            .ok()
            .filter(|w| !matches!(w.kind, WorkloadKind::Job | WorkloadKind::CronJob))
    }

    fn reference(&self) -> Option<WorkloadRef> {
        Some(WorkloadRef {
            kind: self.kind,
            name: self.metadata.name.clone()?,
        })
    }

    fn selected_by(&self, service: &Service) -> bool {
        let labels = self
            .spec
            .template
            .metadata
            .as_ref()
            .and_then(|m| m.labels.as_ref());
        let selector = service.spec.as_ref().and_then(|s| s.selector.as_ref());
        let (Some(labels), Some(selector)) = (labels, selector) else {
            return false;
        };
        !selector.is_empty() && selector.iter().all(|(k, v)| labels.get(k) == Some(v))
    }
}

/// The workload of `objects` that carries the name of an install.
///
/// It is the one the install's public routes lead to, else the only one, else the one named
/// `install`. `None` for a template without one, as a database's operator makes its workloads.
#[must_use]
pub fn main_workload(objects: &[Value], install: &str) -> Option<WorkloadRef> {
    let workloads: Vec<Workload> = objects.iter().filter_map(Workload::read).collect();
    let routed = routed_services(objects);
    let public: Vec<&Workload> = workloads
        .iter()
        .filter(|w| routed.iter().any(|service| w.selected_by(service)))
        .collect();
    if let [one] = public.as_slice() {
        return one.reference();
    }
    if let [one] = workloads.as_slice() {
        return one.reference();
    }
    workloads
        .iter()
        .find(|w| w.metadata.name.as_deref() == Some(install))
        .and_then(Workload::reference)
}

/// The Services the Ingresses of `objects` send requests to.
fn routed_services(objects: &[Value]) -> Vec<Service> {
    let backends: BTreeSet<String> = objects
        .iter()
        .filter_map(|o| Ingress::deserialize(o).ok()?.spec)
        .flat_map(|spec| {
            let paths = spec
                .rules
                .unwrap_or_default()
                .into_iter()
                .filter_map(|rule| rule.http)
                .flat_map(|http| http.paths)
                .map(|path| path.backend);
            spec.default_backend
                .into_iter()
                .chain(paths)
                .collect::<Vec<_>>()
        })
        .filter_map(|backend| Some(backend.service?.name))
        .collect();
    objects
        .iter()
        .filter_map(|o| Service::deserialize(o).ok())
        .filter(|s| {
            s.metadata
                .name
                .as_ref()
                .is_some_and(|name| backends.contains(name))
        })
        .collect()
}

/// The first sign-in of an install: the account its template made at the first start. The
/// password can be another one since, when someone changed it in the application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SignIn {
    /// The email address of the account, when the template asks for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// The Secret key that holds the password.
    pub password: SecretKey,
}

/// The people a template makes an account for, as its inputs name them (`adminPassword` is
/// generated, `adminEmail` is asked for).
const ACCOUNTS: [&str; 2] = ["admin", "owner"];

/// The first sign-in of an install of `template` given `inputs`; `None` when the template
/// generates no password for an administrator or an owner.
#[must_use]
pub fn sign_in(template: &Template, inputs: &BTreeMap<String, String>) -> Option<SignIn> {
    ACCOUNTS.into_iter().find_map(|who| {
        let password = format!("{who}Password");
        let input = template
            .inputs
            .iter()
            .find(|i| i.name == password && i.generate.is_some())?;
        Some(SignIn {
            account: inputs.get(&format!("{who}Email")).cloned(),
            password: input.secret.clone()?,
        })
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::Catalog;

    fn catalog() -> Catalog {
        Catalog::new(&crate::api::fixture().unwrap()).0
    }

    fn deployment(name: &str) -> Value {
        json!({"apiVersion": "apps/v1", "kind": "Deployment", "metadata": {"name": name},
            "spec": {"selector": {"matchLabels": {"app": name}},
                "template": {"metadata": {"labels": {"app": name}}, "spec": {"containers": []}}}})
    }

    fn service(name: &str) -> Value {
        json!({"apiVersion": "v1", "kind": "Service", "metadata": {"name": name},
            "spec": {"selector": {"app": name}}})
    }

    fn ingress(services: &[&str]) -> Value {
        let paths: Vec<Value> = services
            .iter()
            .map(|name| {
                json!({"path": format!("/{name}"), "pathType": "Prefix",
                    "backend": {"service": {"name": name, "port": {"number": 80}}}})
            })
            .collect();
        json!({"apiVersion": "networking.k8s.io/v1", "kind": "Ingress",
            "metadata": {"name": "public"}, "spec": {"rules": [{"http": {"paths": paths}}]}})
    }

    fn name_of(objects: &[Value]) -> Option<String> {
        main_workload(objects, "app").map(|w| w.name)
    }

    #[test]
    fn the_name_goes_on_the_workload_the_public_route_leads_to() {
        let objects = [
            deployment("app"),
            deployment("front"),
            service("app"),
            service("front"),
            ingress(&["front"]),
        ];
        assert_eq!(name_of(&objects).as_deref(), Some("front"));
    }

    #[test]
    fn without_one_public_workload_it_goes_on_the_only_one_or_the_one_named_after_the_install() {
        assert_eq!(name_of(&[deployment("worker")]).as_deref(), Some("worker"));
        let two = [deployment("worker"), deployment("app")];
        assert_eq!(name_of(&two).as_deref(), Some("app"));
        let both_public = [
            deployment("app"),
            deployment("api"),
            service("app"),
            service("api"),
            ingress(&["app", "api"]),
        ];
        assert_eq!(name_of(&both_public).as_deref(), Some("app"));
        assert_eq!(name_of(&[deployment("a"), deployment("b")]), None);
        let job = json!({"apiVersion": "batch/v1", "kind": "Job", "metadata": {"name": "app"},
            "spec": {"template": {"spec": {}}}});
        assert_eq!(name_of(&[job]), None);
    }

    #[test]
    fn every_template_that_routes_a_domain_has_a_workload_for_the_name() {
        for template in catalog().templates().unwrap() {
            assert!(
                !template.needs_domain || template.main.is_some(),
                "{}",
                template.id
            );
        }
    }

    #[test]
    fn a_sign_in_names_the_account_only_when_the_template_asked_for_it() {
        let catalog = catalog();
        let of = |id: &str, inputs| sign_in(&catalog.template(id).unwrap(), &inputs);
        let email = [("adminEmail".to_owned(), "me@example.com".to_owned())];
        let asked = of("wordpress", email.into()).unwrap();
        assert_eq!(asked.account.as_deref(), Some("me@example.com"));
        assert_eq!(asked.password.key, "admin-password");
        assert_eq!(of("miniflux", BTreeMap::new()).unwrap().account, None);
        assert_eq!(of("browserless", BTreeMap::new()), None);
    }
}
