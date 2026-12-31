#![doc = include_str!("../README.md")]
#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

pub mod access;
pub mod api_token;
pub mod builds;
mod built_service;
mod certificates;
mod change;
pub mod checks;
pub mod compose;
mod create;
mod delete;
mod draft;
pub mod edit;
mod error_pages;
pub mod fields;
mod image_service;
mod ip_limits;
pub mod json;
pub mod made;
pub mod members;
mod objects;
mod owned;
mod plan;
mod pod_security;
mod port;
mod project;
mod project_deletion;
mod public_port;
mod release_changes;
pub mod releases;
mod reload;
pub mod reservation;
mod resume;
mod route;
mod route_backend;
pub mod rules;
mod s3_keys;
pub mod servers;
mod settings;
mod shared;
mod tasks;
pub mod terminal;

pub use built_service::{
    BRANCH_PATTERN, BuildInput, BuildSource, BuiltServiceChange, GitAccess, KEEL_WEBHOOK,
    Repository, SECRETS_UNREAD, SSH_PRIVATE_KEY, SetBuildChange, deploy_key_host, parse_repository,
    variables_name,
};
pub use certificates::{CheckedCertificate, IssuerRead, own_secret_name};
pub use change::{
    AddDomainChange, BasicAuthUser, BuildMethod, BuildOptionsChange, CachePolicy,
    CertificateChange, CertificateSource, Change, ChangeReads, CommandUnprovenReason,
    ConnectionRef, ContainerCapabilities, CopyS3KeysChange, DataEdit, DataKind, DomainRoute,
    EgressLimitChange, EnvImportChange, ErrorPageHtml, FILLED_AT_APPLY, FieldConflict,
    FieldManager, FieldOwners, FileContent, Fill, GatewayParent, HttpOnlyReason, IpAllowChange,
    KeptReason, LabelVolumeChange, NameValue, NewObjectStorage, ObjectName, Plan, PlanClass,
    PlanRequest, PlannedObject, ProbeKind, PublicPortChange, Random, RandomEncoding, RouteKind,
    RouteRef, S3Keys, SecretValues, TakeOver, Target, TemplateChange, TemplateUpgrade, Update,
    Warning, Write,
};
pub use checks::{
    AccessMode, ExecCheck, HttpCheck, HttpScheme, PortCheck, ProbeHandler, ProbeRequest,
    ResourceRef, VolumeRequest,
};
pub use create::{ServedKind, create_order, created_object, resolve};
pub use delete::{DataClaims, MONGODB_CLAIMS_FINALIZER, data_claims};
pub use draft::{Draft, DraftNote};
pub use image_service::{
    HostPort, IMAGE_PATTERN, ImagePull, ImageServiceChange, RegistryLogin, ServiceValue,
    ServiceVariable, ServiceVolume, WaitFor, image_service_objects,
};
pub use ip_limits::egress_limit_name;
pub use owned::{Owned, made_for, owned, workload_of};
pub use plan::{
    ClusterInputs, ErrorKind, Fetched, Input, NodeCapacity, PlanError, PlanSettings, RESTARTED_AT,
    Reads, StorageClassInfo, Words, class_of, plan, plan_left, plan_with,
};
pub use project::{DEFAULT_ACCOUNT, checked_display_name, project_namespace};
pub use project_deletion::{
    BackupDeletion, BackupFate, BackupKind, BackupStore, DatabaseDeletion, DeletionInput, HeldBy,
    ProjectBackup, ProjectDeletion, ProjectObject, VolumeDeletion,
};
pub use public_port::public_service_name;
pub use release_changes::Difference;
pub use releases::{Release, ReleasePods};
pub use resume::{ResumedObject, left_deletions};
pub use rules::{
    EnvEdit, EnvSet, EnvSource, EnvValueFrom, FieldChange, FieldRef, KeyRef, LABEL_SERVICE,
    SERVICE_LABEL, SecretValueFrom, service_labels,
};
pub use tasks::{KEPT_RUNS_MAX, TASK_NAME_MAX};
pub use zeabur_model::TaskConcurrency;
pub use zeabur_model::adapters::gateway::{Attachable, Listener, attachable};
pub use zeabur_model::kernel::names::Conventions;
