//! The API against an in-memory cluster, in one test binary
//! (<https://doc.rust-lang.org/cargo/reference/cargo-targets.html#integration-tests>); the
//! cluster tests on k3s are their own binary, `kubernetes`.

mod account;
mod api;
mod api_tokens;
mod autoscalers;
mod backups;
mod bucket_files;
mod certificates;
mod change_events;
mod cluster_name;
mod cluster_tools;
#[cfg(test)]
#[path = "../common/mod.rs"]
mod common;
mod components;
mod creations;
mod databases;
mod deploy_from_git;
mod domains;
mod durability;
mod evidence;
mod exec;
mod feature_used;
mod files;
mod github_app;
mod head;
mod images;
mod incidents;
mod log_history;
mod maintenance;
mod members;
mod metrics_history;
mod namespace;
mod node_shell;
mod notifications;
mod placement;
mod pod_security;
mod preview;
mod project_deletion;
mod releases;
mod reloader;
mod rollout;
mod s3_destinations;
mod source_upload;
mod storage;
#[cfg(test)]
mod support;
mod templates;
mod terminal;
mod timeline;
mod trace;
mod usage;
#[cfg(test)]
mod velero;
mod volume_restores;
mod writes;
mod zeabur_version;
