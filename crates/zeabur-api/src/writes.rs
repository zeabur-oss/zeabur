//! The writes of a cluster plan and its apply ([`zeabur_apply`]), with what only the server has:
//! its plan key, its clock and the keys of the S3 destinations an apply copies.

pub(crate) mod object;

use std::sync::Arc;

pub use zeabur_apply::ClusterWrite;
use zeabur_apply::sealing::PlanKey;
pub(crate) use zeabur_apply::{Sealer, carry_out, in_scope, review, yaml};
use zeabur_apply::{open_sealed, refuse_fill};
use zeabur_core::problem::{AppliedObject, Kind, Problem};
use zeabur_kube::Cluster;
use zeabur_plan::Fill;

use crate::cluster::s3_destinations;
use crate::error::ApiError;
use crate::handlers::AppState;

/// The key plans seal with.
///
/// # Errors
///
/// `500` when the server could not make one when it started.
pub(crate) fn plan_key(state: &AppState) -> Result<Arc<PlanKey>, ApiError> {
    state.plan_key.clone().ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::Internal,
            "Zeabur could not make a token key when it started, so it cannot plan changes.",
        ))
    })
}

/// The sealer of a plan the person of `cluster` makes now.
///
/// # Errors
///
/// `500` without a plan key; what [`Sealer::new`] answers.
pub(crate) async fn sealer(state: &AppState, cluster: &dyn Cluster) -> Result<Sealer, ApiError> {
    Ok(Sealer::new(plan_key(state)?, (state.clock)(), cluster).await?)
}

/// Writes into the `stringData` of each write the keys of the S3 destination its fill names, read
/// now as the person, so a write never carries keys older than the destination's.
///
/// # Errors
///
/// What [`s3_destinations::keys`] refuses; `400` for a deploy key, which a cluster plan never
/// fills, or a write without `stringData`.
async fn fill_copies(cluster: &dyn Cluster, writes: &mut [ClusterWrite]) -> Result<(), ApiError> {
    for write in writes {
        let values = match &write.fill {
            None | Some(Fill::Sealed { .. } | Fill::OwnerUid) => continue,
            Some(Fill::DeployKey) => {
                return Err(ApiError::from(refuse_fill(
                    &write.target,
                    "a cluster plan never makes a deploy key",
                )));
            }
            Some(Fill::Random { .. }) => {
                return Err(ApiError::from(refuse_fill(
                    &write.target,
                    "a cluster plan never makes a random value",
                )));
            }
            Some(Fill::SecretValues(_) | Fill::KeptFile { .. } | Fill::EditedKey { .. }) => {
                return Err(ApiError::from(refuse_fill(
                    &write.target,
                    "a cluster plan never copies a project's Secret",
                )));
            }
            Some(Fill::S3Keys(copy)) => {
                let (access, secret) = s3_destinations::keys(cluster, &copy.destination).await?;
                vec![
                    (copy.access_key_id.clone(), access),
                    (copy.secret_access_key.clone(), secret),
                ]
            }
            Some(Fill::S3CredentialsFile { destination, key }) => {
                let (access, secret) = s3_destinations::keys(cluster, destination).await?;
                vec![(
                    key.clone(),
                    zeabur_modules::velero::cluster::credentials_file(&access, &secret),
                )]
            }
        };
        write
            .write
            .set_string_data(values)
            .ok_or_else(|| refuse_fill(&write.target, "its write has no stringData"))?;
    }
    Ok(())
}

/// Opens the sealed fills of `writes` for the person of `cluster`, then sends them as the person
/// and returns them as `Kind/name`.
///
/// # Errors
///
/// What [`open_sealed`] and [`fill_copies`] refuse; what [`zeabur_apply::run_to_end()`] stops at.
pub(crate) async fn apply(
    state: &AppState,
    cluster: &Arc<dyn Cluster>,
    mut writes: Vec<ClusterWrite>,
) -> Result<Vec<String>, ApiError> {
    if writes
        .iter()
        .any(|w| matches!(w.fill, Some(Fill::Sealed { .. })))
    {
        let person = cluster
            .whoami()
            .await
            .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
        open_sealed(&*plan_key(state)?, &person, (state.clock)(), &mut writes)?;
    }
    fill_copies(cluster.as_ref(), &mut writes).await?;
    let applied = carry_out(cluster, &writes).await?;
    Ok(applied
        .iter()
        .map(|made| format!("{}/{}", made.kind, made.name))
        .collect())
}

/// `error`, of what an apply does after its writes, with the effects of those writes.
pub(crate) fn after(mut error: ApiError, applied: Vec<AppliedObject>) -> ApiError {
    error.0.applied = applied;
    error
}
