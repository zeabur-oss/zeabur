#![doc = include_str!("../README.md")]
#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

mod diagnose;
mod durability;
mod event;
mod incident;
mod operations;
mod rules;
mod trace;

pub use diagnose::{
    Namespace, Owner, RECENT, diagnose, failed_job_owners, missing_claim, refused_port, shortage,
};
pub use durability::EphemeralData;
pub use event::Event;
pub use incident::{
    Component, ComponentKind, NodeState, Reach, Wide, components, incidents, link, link_project,
    node_states,
};
pub use rules::{
    BUILTIN, ClusterTraits, DanglingRoute, HealthChecks, IngressClassFact, IngressToHttpRoute,
    Input, NamespaceFact, OpenStore, ProjectPolicy, RETIRED_INGRESS_CONTROLLERS, ResourceLimits,
    Rule, cluster_gaps, evaluate, pod_security_warn, retired_classes,
};
pub use trace::{
    Certificate, Certificates, Challenge, Resolved, TraceInput, diagnoses as trace_diagnoses,
    ingress_records, names_to_resolve, public_addresses, trace,
};
pub use zeabur_model::kernel::names::GatewayRef;
