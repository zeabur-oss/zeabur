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

pub use diagnose::{
    Namespace, Owner, RECENT, diagnose, failed_job_owners, missing_claim, refused_port, shortage,
};
pub use durability::{
    EphemeralData, OPERATORS, Operator, data_in_container, databases_without_operator,
};
pub use event::Event;
pub use problem::{
    Component, ComponentKind, NodeState, Reach, components, has_problems, node_problem,
    node_states, problems, rank,
};
pub use rules::{
    BUILTIN, ClusterTraits, DanglingRoute, HealthChecks, IngressClassFact, IngressToHttpRoute,
    Input, NamespaceFact, OpenStore, ProjectPolicy, RETIRED_INGRESS_CONTROLLERS, ResourceLimits,
    Rule, cluster_gaps, evaluate, pod_security_warn, policies_not_enforced, retired_classes,
    suggest_memory_by_use,
};
pub use trace::{
    Certificate, Certificates, Challenge, Resolved, TraceInput, diagnoses as trace_diagnoses,
    ingress_records, names_to_resolve, public_addresses, trace,
};
pub use zeabur_model::kernel::names::GatewayRef;
