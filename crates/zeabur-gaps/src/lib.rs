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
mod operations;
mod problem;
mod rules;
mod trace;

pub use diagnose::fault::diagnosis;
pub use diagnose::traffic::{TargetPort, same_protocol, target_port};
pub use diagnose::{
    Namespace, Owner, RECENT, diagnose, failed_job_owners, missing_claim, refused_port, shortage,
};
pub use durability::{EphemeralData, data_in_container};
pub use event::Event;
pub use problem::{
    Causes, Component, ComponentKind, Explained, NodeState, has_problems, node_problem,
    node_states, rank, service_problems,
};
pub use rules::{
    BUILTIN, ClusterTraits, DanglingRoute, IngressClassFact, Input, NamespaceFact, OpenStore,
    ProjectPolicy, RETIRED_INGRESS_CONTROLLERS, Rule, SERVER_SETTINGS, ServerSetting,
    builds_permission, cluster_gaps, evaluate, pod_security_warn, policies_not_enforced,
};
pub use trace::{
    Certificate, Certificates, Challenge, Resolved, TraceInput, Unresolved,
    diagnoses as trace_diagnoses, ingress_records, names_to_resolve, public_addresses, trace,
};
pub use zeabur_model::kernel::names::GatewayRef;
