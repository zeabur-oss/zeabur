//! The sizes a new service can take, as the plan writes them: [`zeabur_plan::service_resources`].

use std::collections::BTreeMap;

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_kube::k8s_openapi::api::core::v1::ResourceRequirements;
use zeabur_kube::k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use zeabur_plan::{ServiceSize, service_resources};

use crate::extract::Json;
use crate::handlers::Person;

/// Every size, smallest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceSizeList {
    /// Small, then medium, then large.
    pub items: Vec<ServiceSizePreset>,
}

/// What each instance of a service of one size reserves and may use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceSizePreset {
    /// The size, as a new service's change names it.
    pub size: ServiceSize,
    /// What the container reserves.
    pub requests: ServiceSizeRequests,
    /// What the container may use at most.
    pub limits: ServiceSizeLimits,
}

/// The CPU and memory a size reserves, as Kubernetes quantities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceSizeRequests {
    /// CPU, such as `250m`.
    pub cpu: String,
    /// Memory, such as `256Mi`.
    pub memory: String,
}

/// The memory a size may use at most; CPU has no limit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceSizeLimits {
    /// Memory, such as `512Mi`.
    pub memory: String,
}

const SIZES: [ServiceSize; 3] = [ServiceSize::Small, ServiceSize::Medium, ServiceSize::Large];

fn quantity(list: Option<&BTreeMap<String, Quantity>>, name: &str) -> String {
    list.and_then(|list| list.get(name))
        .map_or_else(String::new, |q| q.0.clone())
}

fn preset(size: ServiceSize) -> ServiceSizePreset {
    let ResourceRequirements {
        requests, limits, ..
    } = service_resources(size);
    ServiceSizePreset {
        size,
        requests: ServiceSizeRequests {
            cpu: quantity(requests.as_ref(), "cpu"),
            memory: quantity(requests.as_ref(), "memory"),
        },
        limits: ServiceSizeLimits {
            memory: quantity(limits.as_ref(), "memory"),
        },
    }
}

/// The sizes a new service can take, with what each instance of each reserves and may use.
#[utoipa::path(get, path = "/api/v1/service-sizes", tag = "projects",
    operation_id = "listServiceSizes",
    responses((status = 200, body = ServiceSizeList)))]
pub(crate) async fn list(Person(_): Person) -> Json<ServiceSizeList> {
    Json(ServiceSizeList {
        items: SIZES.into_iter().map(preset).collect(),
    })
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_types,
        reason = "reads the planned Deployment as JSON"
    )]

    use serde_json::{Value, json};
    use zeabur_model::PodSecurityLevel;
    use zeabur_plan::{ImageServiceChange, image_service_objects};

    use super::*;

    fn planned(size: ServiceSize) -> Value {
        let change = ImageServiceChange {
            name: "web".to_owned(),
            image: "nginx:1.27".to_owned(),
            port: None,
            more_ports: Vec::new(),
            host: None,
            variables: Vec::new(),
            secret_variables: true,
            volumes: Vec::new(),
            size,
            replicas: 1,
            registry: None,
            security: PodSecurityLevel::Baseline,
            command: Vec::new(),
            args: Vec::new(),
            wait_for: None,
        };
        let objects = image_service_objects(&change, None).unwrap();
        let deployment = objects
            .into_iter()
            .find(|o| o["kind"] == "Deployment")
            .unwrap();
        deployment["spec"]["template"]["spec"]["containers"][0]["resources"].clone()
    }

    #[test]
    fn each_size_shows_what_the_plan_writes_for_it() {
        for size in SIZES {
            let shown = preset(size);
            assert_eq!(
                planned(size),
                json!({
                    "requests": {"cpu": shown.requests.cpu, "memory": shown.requests.memory},
                    "limits": {"memory": shown.limits.memory},
                }),
                "{size:?}"
            );
        }
    }
}
