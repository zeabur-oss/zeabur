//! The API against an in-memory cluster, in one test binary
//! (<https://doc.rust-lang.org/cargo/reference/cargo-targets.html#integration-tests>); the
//! cluster tests on k3s are their own binary, `kubernetes`.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

mod account;
mod affected_objects;
mod ai_builder;
mod api;
mod api_tokens;
mod attacks;
mod autoscalers;
mod backups;
mod bucket_files;
mod build_permissions;
mod certificates;
mod change_events;
mod change_impact;
mod cluster_disks;
mod cluster_name;
mod cluster_tools;
#[cfg(test)]
#[path = "../common/mod.rs"]
mod common;
mod component_health;
mod component_users;
mod components;
mod connected_apps;
mod continued_apply;
mod creations;
mod crowdsec;
mod database_changes;
mod database_restores;
mod databases;
mod decisions;
mod deploy_from_git;
mod domains;
mod durability;
mod event_scaling;
mod evidence;
mod exec;
mod feature_used;
mod files;
mod git_inspect;
mod github_app;
mod head;
mod history;
mod images;
mod log_history;
mod maintenance;
mod members;
mod metrics_history;
mod namespace;
mod notifications;
mod object_storage;
mod own_terminal;
mod placement;
mod pod_security;
mod preview;
mod problem_lists;
mod project_deletion;
mod releases;
mod reloader;
mod request_log;
mod reservation;
mod response;
mod reviewed_is_sent;
mod rollout;
mod s3_destinations;
mod scenes;
mod schemas;
mod service_servers;
mod setting_writes;
mod socket;
mod source_upload;
mod storage;
mod store_fences;
#[cfg(test)]
mod support;
mod task_runs;
mod templates;
mod terminal;
mod timeline;
mod trace;
mod uploads;
mod uptime;
mod usage;
#[cfg(test)]
mod velero;
mod volume_backups;
mod volume_restores;
mod vulnerabilities;
mod writes;
mod zeabur_version;

/// The `reason` of the Status an answer gives for its main read: `NotFound` when the component is
/// not installed, `Forbidden` when the read was refused, empty when it read.
#[cfg(test)]
fn read_error(answer: &serde_json::Value) -> &str {
    answer["error"]["reason"].as_str().unwrap_or_default()
}
