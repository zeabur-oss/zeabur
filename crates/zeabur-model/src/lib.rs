#![doc = include_str!("../README.md")]
#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

/// Conventions of third-party tools: Helm, Argo CD, Flux, operators, Gateway API.
pub mod adapters;
mod attribution;
mod build_limits;
mod container;
mod details;
mod diagnosis;
mod gap;
pub mod gateway;
mod health;
pub mod http_route;
pub mod id;
pub mod image;
mod image_updates;
/// Names, quantities, JSON Patch and the values every layer shares.
pub mod kernel;
mod network;
pub mod node_match;
#[cfg(feature = "openapi")]
pub mod object_schema;
pub mod placement;
mod pod_security;
mod project;
mod provenance;
/// Whether a workload or a pod has reached its spec, as kstatus computes it.
pub mod readiness;
mod reload;
mod source;
mod start_command;
pub mod starting;
pub mod status;
pub mod table;
pub mod tolerations;
mod trace;
mod workload;

pub use attribution::{Attribution, LocalObjectRef, NamespaceAttribution, Ownership, WorkloadRef};
pub use build_limits::{ProjectBuildLimits, is_build_quantity};
pub use container::{
    Container, ContainerPort, ContainerResources, EnvVar, ImportedEnv, Mount, MountCategory,
    PendingRestart, ProbeHandler, ProbeSummary, Probes,
};
pub use details::{DESCRIPTION_MAX, DISPLAY_NAME_MAX, ProjectDetails, ProjectIcon, display_name};
pub use diagnosis::{
    AffectedNode, AffectedService, Diagnosis, DiagnosisKind, DiagnosisReason, DiagnosisSeverity,
    Fault, FaultLayer, Fixer, ListedProblem, Message, PortFix, Remedy,
};
pub use gap::{Citation, Fix, Gap, GapGroup, GapRule, Severity, SkippedSuggestions};
pub use health::{Health, PodCause, ProjectHealth, ServiceStatus, StatusWord};
pub use http_route::{GATEWAY_GROUP, HttpRouteExt, ParentKey, accepted, forwards};
pub use image_updates::{
    ImagePolicy, ImageUpdates, KEEL_ANNOTATIONS, KEEL_FORCE, KEEL_HOURLY, KEEL_MATCH_TAG,
    KEEL_POLICY, KEEL_POLL, KEEL_POLL_SCHEDULE, KEEL_TRIGGER, UpdateSetting, UpdateWindow, Weekday,
};
pub use kernel::quantity::ResourceList;
pub use network::{
    Endpoint, OpenedPort, Port, PortAddress, PortAddressKind, PortProtocol, Route, RouteMiddleware,
    RouteRule, RouteTls, TransportProtocol, tls_entry,
};
pub use pod_security::{PodSecurityLevel, PodSecuritySetting, RunAs};
pub use project::{
    BuildMatchReason, BuildSourceMatch, Connection, ConnectionEvidence, DataStore, Owner,
    PageServer, Project, Reader, ReaderPart, Relation, RelationKind, Resource, ResourceKind,
    Service, ServiceRole, WorkloadSelector,
};
pub use provenance::{Provenance, Tool};
pub use reload::ConfigReload;
pub use source::{Evidence, ObjectRef, ObjectReference, Source, SourceKind};
pub use start_command::StartCommand;
pub use status::{AccessReview, Listed, Loaded, Status, StatusCause, StatusDetails};
pub use trace::{
    AddressKind, AddressState, CertificateCheck, DnsRecord, DnsState, DomainCheck, DomainSetup,
    Hop, HopStatus, HopStep, RouteTrace, is_sslip, reads_as_address,
};
pub use workload::{
    Classification, ContainerStatusSummary, ContainerTermination, ContainerWaiting, POD_TEMPLATES,
    PodSummary, PodTemplateAt, Replicas, TaskConcurrency, TaskSchedule, WorkloadKind,
    WorkloadSummary, pod_template_path,
};

/// `skip_serializing_if` helper: a `false` flag is left out, so the wire form only names flags
/// that are set.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_false(value: &bool) -> bool {
    !*value
}

#[cfg(test)]
mod tests {
    use zeabur_test_support::names::assert_serde_names;

    use super::*;

    #[test]
    fn derived_names_are_the_ones_serde_writes() {
        assert_serde_names(DiagnosisReason::as_str);
        assert_serde_names(GapRule::as_str);
        assert_serde_names(PodSecurityLevel::as_str);
        assert_serde_names(ProjectIcon::as_str);
        assert_serde_names(ResourceKind::as_str);
        assert_serde_names(WorkloadKind::as_str);
    }
}
