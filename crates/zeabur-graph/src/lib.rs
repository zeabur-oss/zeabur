#![doc = include_str!("../README.md")]
#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

mod attribution;
pub mod builds;
mod connections;
mod env;
mod evidence;
pub mod fields;
mod health;
pub mod manifest;
mod mounts;
mod network;
mod owners;
mod ownership;
pub mod placement;
pub mod pod_security;
mod pods;
mod project;
mod readers;
mod restart;
mod snapshot;
mod workload;

pub use attribution::{
    attribute, attribution, created_by_claim_template, ingress_backends, ingress_routes_only_to,
    is_machinery_secret, is_ordinal, mounts_subpath, relations, spec_references,
};
pub use connections::{connections, data_store, named_hosts, names_host};
pub use env::{env, env_from};
pub use evidence::{Controller, Evidence, PodUse, evidence};
pub use health::{crash_looping, failing, pod_health, status};
pub use mounts::mounts;
pub use network::{port_protocol, ports, with_node_addresses};
pub use owners::owners;
pub use ownership::{ObjectKey, OwnerGraph, controller_of, maintenance_of};
pub use pods::{WorkloadPods, pods_of, replaced_pods, summary as pod_summary};
pub use project::{endpoint, opened_port, project, project_with, provenance, with_http_routes};
pub use readers::{Address, Source, readers};
pub use snapshot::{DeclaredObject, OtherObject, OwnerObject, Snapshot};
pub use workload::{
    Stage, Workload, classify, classify_with, conditions, deployment_stage, on_delete, readiness,
    replicas, rolled_out, stage, stalled, summarise, summarise_with, workloads,
};
