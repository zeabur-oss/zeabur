//! The changes of a form, opened into the changes they stand for before anything else in the plan
//! sees the request. Each form reads what it needs from the cluster as the person.

use zeabur_kube::Cluster;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_plan::{Change, PlanNote, PlanRequest};

use crate::error::ApiError;
use crate::projects::{
    build_options, private_address, project_isolation, volume_backups, volume_restores,
};

/// A request with its forms opened, and what they note.
pub(crate) struct Opened {
    pub request: PlanRequest,
    pub notes: Vec<PlanNote>,
}

const fn is_form(change: &Change) -> bool {
    matches!(
        change,
        Change::IsolateProject
            | Change::AllowNamespace { .. }
            | Change::DisallowNamespace { .. }
            | Change::PrivateAddress(_)
            | Change::BuildOptionsForm(_)
            | Change::BackUpVolume(_)
            | Change::StopVolumeBackups { .. }
            | Change::BackUpVolumeNow { .. }
            | Change::RestoreVolume(_)
    )
}

/// `request` with each form change in `project` replaced by its changes, in place.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "every change that is not a form passes as it is"
)]
pub(crate) async fn open(
    cluster: &dyn Cluster,
    project: &str,
    request: PlanRequest,
    now: Timestamp,
) -> Result<Opened, ApiError> {
    if !request.changes.iter().any(is_form) {
        return Ok(Opened {
            request,
            notes: Vec::new(),
        });
    }
    let mut changes = Vec::with_capacity(request.changes.len());
    let mut notes = Vec::new();
    for change in request.changes {
        match change {
            Change::IsolateProject => changes.push(project_isolation::isolate(project)),
            Change::AllowNamespace { from } => {
                changes.push(project_isolation::allow(project, &from)?);
            }
            Change::DisallowNamespace { policy } => {
                changes.push(project_isolation::disallow(&policy)?);
            }
            Change::PrivateAddress(form) => {
                let (service, said) = private_address::open(cluster, project, &form, now).await?;
                changes.push(service);
                notes.extend(said);
            }
            Change::BuildOptionsForm(form) => {
                changes.extend(build_options::open(cluster, project, &form, now).await?);
            }
            Change::BackUpVolume(form) => changes.extend(volume_backups::open(project, &form)?),
            Change::StopVolumeBackups { claim } => {
                changes.extend(volume_backups::open_stop(cluster, project, &claim).await?);
            }
            Change::BackUpVolumeNow { claim } => {
                changes.push(volume_backups::open_now(cluster, project, &claim, now).await?);
            }
            Change::RestoreVolume(form) => {
                changes.extend(volume_restores::open(cluster, project, &form, now).await?);
            }
            other => changes.push(other),
        }
    }
    Ok(Opened {
        request: PlanRequest { changes },
        notes,
    })
}
