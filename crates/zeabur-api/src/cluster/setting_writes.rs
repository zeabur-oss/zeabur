//! `POST /api/v1/cluster/settings/apply`: sends the reviewed writes of any cluster setting, and the
//! table of what each setting may write (`table`).
//!
//! A new setting needs a plan, a [`ClusterSetting`] and its rows. Everything is written as the
//! person, so RBAC decides whether they may.

use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_catalog_engine::objects::CHART_NAMESPACE;
use zeabur_core::names::never_a_project;
use zeabur_kube::helm_controller::helmchartconfigs::HelmChartConfig;
use zeabur_kube::k8s_openapi::api::batch::v1::Job;
use zeabur_kube::k8s_openapi::api::core::v1::{ConfigMap, Namespace, Node, Secret};
use zeabur_kube::k8s_openapi::api::networking::v1::NetworkPolicy;
use zeabur_kube::{Cluster, ResourceRef};
use zeabur_model::kernel::builder::RoleBinding;
use zeabur_model::kernel::object::ObjectTarget;
use zeabur_modules::alertmanager as am;
use zeabur_modules::velero::{self, cluster as v};
use zeabur_modules::zeabur_builder::{AGENT, CLUSTER_BUILDERS};
use zeabur_plan::Write;
use zeabur_telemetry::{Feature, RestoreKind};

use super::backups::BackupsPlanRequest;
use super::maintenance::NodeAction;
use super::reservation::{self, builds};
use super::{
    ai_builder, backups, build_permissions, github_app, node_labels, s3_destinations, store_fences,
};
use crate::error::{ApiError, Problems};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::notifications::NotificationsPlanRequest;
use crate::writes::{self, ClusterWrite};

/// The setting a plan was made for.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClusterSetting {
    /// The AI builder.
    AiBuilder,
    /// The cluster's backups.
    Backups {
        /// The request the plan was made from.
        request: BackupsPlanRequest,
    },
    /// The projects Zeabur Builder may build in.
    BuildPermissions,
    /// The GitHub App and its installations.
    GithubApp,
    /// The labels of a node.
    NodeLabels {
        /// The node's name.
        node: String,
    },
    /// The maintenance of a node.
    NodeMaintenance {
        /// The node's name.
        node: String,
        /// The action that was planned.
        action: NodeAction,
    },
    /// Who can use a node.
    NodeReservation {
        /// The node's name.
        node: String,
    },
    /// The channels that receive alerts.
    Notifications {
        /// The project; absent for the cluster's channels.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<String>,
        /// The request the plan was made from.
        request: NotificationsPlanRequest,
    },
    /// An S3 destination.
    S3Destination {
        /// Its name.
        name: String,
    },
    /// The policy that fences a store.
    StoreFence {
        /// The policy's name.
        name: String,
    },
}

/// A reviewed plan to carry out.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ClusterSettingApply {
    /// The setting.
    pub setting: ClusterSetting,
    /// The writes the plan returned.
    pub writes: Vec<ClusterWrite>,
}

/// What an apply wrote.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ClusterSettingApplied {
    /// The objects written, `Kind/name`.
    pub written: Vec<String>,
}

/// The names or namespaces a row takes.
enum Is {
    /// None: the namespace of a cluster-scoped object.
    Absent,
    One(String),
    Any,
    Like(fn(&str) -> bool),
}

impl Is {
    fn takes(&self, name: &str) -> bool {
        match self {
            Self::Absent => name.is_empty(),
            Self::One(one) => !name.is_empty() && name == one,
            Self::Any => !name.is_empty(),
            Self::Like(like) => !name.is_empty() && like(name),
        }
    }
}

fn one(name: &str) -> Is {
    Is::One(name.to_owned())
}

/// Objects that a setting writes, and how.
struct Row {
    resource: ResourceRef,
    namespace: Is,
    name: Is,
    write: Box<dyn Fn(&ClusterWrite) -> bool + Send>,
}

impl Row {
    fn takes(&self, write: &ClusterWrite) -> bool {
        let target = &write.target;
        target.resource == self.resource
            && self.namespace.takes(&target.namespace)
            && self.name.takes(&target.name)
            && (self.write)(write)
    }
}

fn row(
    resource: ResourceRef,
    namespace: Is,
    name: Is,
    write: impl Fn(&ClusterWrite) -> bool + Send + 'static,
) -> Row {
    Row {
        resource,
        namespace,
        name,
        write: Box::new(write),
    }
}

/// The write `planned` and no other.
fn exactly<K: zeabur_kube::k8s_openapi::Resource>(planned: ClusterWrite) -> Row {
    let ObjectTarget {
        namespace, name, ..
    } = planned.target;
    row(
        ResourceRef::of::<K>(),
        Is::One(namespace),
        Is::One(name),
        move |w| w.write == planned.write && w.fill == planned.fill,
    )
}

const fn creates(w: &ClusterWrite) -> bool {
    matches!(w.write, Write::Create { .. })
}

const fn patches(w: &ClusterWrite) -> bool {
    matches!(w.write, Write::Patch { .. })
}

const fn deletes(w: &ClusterWrite) -> bool {
    matches!(w.write, Write::Delete { .. })
}

const fn puts(w: &ClusterWrite) -> bool {
    creates(w) || patches(w)
}

const fn changes(w: &ClusterWrite) -> bool {
    puts(w) || deletes(w)
}

/// What a plan for `setting` may write. A write that no row takes is refused.
async fn table(
    state: &AppState,
    cluster: &dyn Cluster,
    setting: &ClusterSetting,
) -> Result<Vec<Row>, ApiError> {
    let config_maps = ResourceRef::of::<ConfigMap>;
    let namespaces = ResourceRef::of::<Namespace>;
    let nodes = ResourceRef::of::<Node>;
    let secrets = ResourceRef::of::<Secret>;
    Ok(match setting {
        ClusterSetting::AiBuilder => vec![
            row(
                secrets(),
                Is::Like(|project| !never_a_project(project)),
                Is::Like(ai_builder::generated),
                changes,
            ),
            row(CLUSTER_BUILDERS.resource(), Is::Absent, one(AGENT), changes),
        ],
        ClusterSetting::Backups { request } => {
            backup_rows(&backups::installed_velero(cluster).await?, request)
        }
        ClusterSetting::BuildPermissions => build_permissions::grants(cluster)
            .await?
            .into_iter()
            .map(exactly::<RoleBinding>)
            .collect(),
        ClusterSetting::GithubApp => vec![
            row(
                secrets(),
                one(github_app::NAMESPACE),
                one(github_app::SECRET),
                puts,
            ),
            row(
                config_maps(),
                one(github_app::NAMESPACE),
                one(github_app::GRANTS),
                puts,
            ),
            row(
                config_maps(),
                Is::Any,
                one(github_app::PROJECT_CONFIG_MAP),
                puts,
            ),
        ],
        ClusterSetting::NodeLabels { node } => {
            vec![row(nodes(), Is::Absent, one(node), node_labels::is_change)]
        }
        ClusterSetting::NodeMaintenance { node, action } => {
            let write = match action {
                NodeAction::Remove => deletes,
                NodeAction::Cordon | NodeAction::Uncordon => patches,
            };
            vec![row(nodes(), Is::Absent, one(node), write)]
        }
        ClusterSetting::NodeReservation { node } => reservation::kinds()
            .into_iter()
            .map(|service| row(service, Is::Any, Is::Any, patches))
            .chain([
                row(nodes(), Is::Absent, one(node), patches),
                row(
                    ResourceRef::of::<HelmChartConfig>(),
                    one(CHART_NAMESPACE),
                    one(builds::RELEASE),
                    builds::is_settings,
                ),
            ])
            .collect(),
        ClusterSetting::Notifications { project, request } => {
            let namespace = project.as_deref().unwrap_or(am::CLUSTER_NAMESPACE);
            channel_rows(namespace, request)
        }
        ClusterSetting::S3Destination { name } => {
            let own = || one(s3_destinations::NAMESPACE);
            vec![
                row(namespaces(), Is::Absent, own(), creates),
                row(config_maps(), own(), one(name), changes),
                row(secrets(), own(), one(name), changes),
                // The copies of the keys that other settings and projects use.
                row(
                    secrets(),
                    Is::Like(|namespace| namespace != s3_destinations::NAMESPACE),
                    Is::Any,
                    patches,
                ),
            ]
        }
        ClusterSetting::StoreFence { name } => vec![exactly::<NetworkPolicy>(
            store_fences::planned(state, name)?,
        )],
    })
}

/// What a plan for `request` may write with Velero in `velero`.
fn backup_rows(velero: &str, request: &BackupsPlanRequest) -> Vec<Row> {
    let mut rows: Vec<Row> = [
        v::LOCATIONS.resource(),
        velero::SCHEDULES.resource(),
        velero::BACKUPS.resource(),
        v::RESTORES.resource(),
        ResourceRef::of::<Secret>(),
        ResourceRef::of::<ConfigMap>(),
    ]
    .into_iter()
    .map(|resource| row(resource, one(velero), Is::Any, changes))
    .collect();
    if let BackupsPlanRequest::Restore {
        namespace, into, ..
    } = request
    {
        let config_maps = ResourceRef::of::<ConfigMap>();
        rows.push(row(config_maps, one(velero), Is::Any, backups::names_owner));
        for name in [
            namespace.as_str(),
            into.as_deref().unwrap_or_default().trim(),
        ] {
            rows.push(row(
                ResourceRef::of::<Namespace>(),
                Is::Absent,
                one(name),
                creates,
            ));
        }
    }
    rows
}

/// What a plan for `request` may write to the channels in `namespace`.
fn channel_rows(namespace: &str, request: &NotificationsPlanRequest) -> Vec<Row> {
    let own = |resource, name, write: fn(&ClusterWrite) -> bool| {
        row(resource, one(namespace), name, write)
    };
    match request {
        NotificationsPlanRequest::Rules => {
            vec![own(am::RULES.resource(), one(am::RULES_NAME), |w| {
                creates(w) || matches!(w.write, Write::Apply { .. })
            })]
        }
        NotificationsPlanRequest::Test { .. } => {
            vec![own(ResourceRef::of::<Job>(), Is::Any, creates)]
        }
        NotificationsPlanRequest::Add { name, .. }
        | NotificationsPlanRequest::Edit { name, .. }
        | NotificationsPlanRequest::Events { name, .. }
        | NotificationsPlanRequest::Remove { name } => {
            let name = am::object_name(name);
            vec![
                own(ResourceRef::of::<Secret>(), one(&name), changes),
                own(am::CONFIGS.resource(), one(&name), changes),
            ]
        }
    }
}

/// The feature that applying `setting` uses, for the experience program.
const fn feature(setting: &ClusterSetting) -> Option<Feature> {
    match setting {
        ClusterSetting::Backups { request } => match request {
            BackupsPlanRequest::Schedule { .. } | BackupsPlanRequest::Pause { paused: false } => {
                Some(Feature::BackupEnabled)
            }
            BackupsPlanRequest::Restore { .. } => Some(Feature::DataRestored(RestoreKind::Project)),
            BackupsPlanRequest::Location { .. }
            | BackupsPlanRequest::Pause { paused: true }
            | BackupsPlanRequest::BackupNow
            | BackupsPlanRequest::AttachDomains { .. } => None,
        },
        ClusterSetting::GithubApp => Some(Feature::GithubAppConnected),
        ClusterSetting::NodeMaintenance {
            action: NodeAction::Cordon,
            ..
        } => Some(Feature::NodeMaintenance),
        ClusterSetting::Notifications {
            request:
                NotificationsPlanRequest::Add { .. }
                | NotificationsPlanRequest::Edit { .. }
                | NotificationsPlanRequest::Events { .. },
            ..
        } => Some(Feature::NotificationsConfigured),
        ClusterSetting::AiBuilder
        | ClusterSetting::BuildPermissions
        | ClusterSetting::NodeLabels { .. }
        | ClusterSetting::NodeMaintenance { .. }
        | ClusterSetting::NodeReservation { .. }
        | ClusterSetting::Notifications { .. }
        | ClusterSetting::S3Destination { .. }
        | ClusterSetting::StoreFence { .. } => None,
    }
}

/// Sends the reviewed writes of a cluster setting in order, as the person. A write that the
/// setting does not make is refused before any is sent. When one fails, the ones before it stay.
#[utoipa::path(post, path = "/api/v1/cluster/settings/apply", tag = "cluster",
    operation_id = "applyClusterSetting", request_body = ClusterSettingApply,
    responses((status = 200, body = ClusterSettingApplied),
              Problems<400>,
              Problems<403>,
              Problems<404>,
              Problems<409>,
              Problems<422>))]
pub(crate) async fn apply(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(ClusterSettingApply { setting, writes }): Json<ClusterSettingApply>,
) -> Result<Json<ClusterSettingApplied>, ApiError> {
    let rows = table(&state, cluster.as_ref(), &setting).await?;
    writes::in_scope(&writes, |write| {
        let planned = rows.iter().any(|row| row.takes(write));
        (!planned)
            .then_some("Zeabur does not plan it for this setting; make a new plan and review it")
    })?;
    drop(rows);
    backups::check_location_owner(cluster.as_ref(), &writes).await?;
    builds::check_settings(cluster.as_ref(), &writes).await?;
    let written = writes::apply(&state, &cluster, writes).await?;
    if let Some(feature) = feature(&setting) {
        crate::used::tell(&state, feature);
    }
    Ok(Json(ClusterSettingApplied { written }))
}
