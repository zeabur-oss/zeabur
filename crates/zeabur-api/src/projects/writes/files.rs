use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use zeabur_core::problem::{Kind, Problem};
use zeabur_graph::{Snapshot, pods_of, workloads};
use zeabur_kube::Cluster;
use zeabur_kube::files::{self, EntryKind, FilePath, Rights};
use zeabur_model::adapters::provenance::detect_tool;
use zeabur_plan::{Change, PlanRequest, Target, Write};

use crate::error::ApiError;

pub(super) async fn modes(
    cluster: &dyn Cluster,
    snapshot: &Snapshot,
    request: &PlanRequest,
) -> Result<BTreeMap<usize, i32>, ApiError> {
    let mut modes = BTreeMap::new();
    for (index, change) in request.changes.iter().enumerate() {
        let Change::KeepFile {
            workload,
            container,
            path,
            ..
        } = change
        else {
            continue;
        };
        let Some(path) = FilePath::parse(path) else {
            continue;
        };
        let Some(found) = workloads(snapshot)
            .into_iter()
            .find(|w| &w.reference() == workload)
        else {
            continue;
        };
        if detect_tool(found.meta()).is_some()
            || found
                .pod_spec()
                .and_then(|s| s.containers.iter().find(|c| &c.name == container))
                .and_then(|c| c.volume_mounts.as_ref())
                .is_some_and(|mounts| mounts.iter().any(|m| m.mount_path == path.as_str()))
        {
            continue;
        }
        let Some(pod) = pods_of(snapshot, found)
            .into_iter()
            .filter(|p| !p.terminating && p.phase == "Running" && p.containers.contains(container))
            .max_by_key(|p| p.ready)
        else {
            continue;
        };
        let target = files::Target {
            cluster,
            namespace: &snapshot.namespace,
            pod: &pod.name,
            container,
        };
        let stat = files::stat(target, &path).await.ok().flatten();
        if stat.is_some_and(|s| s.kind != EntryKind::File)
            || files::resolve(target, &path)
                .await
                .is_ok_and(|real| real != path)
        {
            return Err(ApiError::from(files::browse::refuse(
                Kind::Refused,
                "Choose a file outside linked folders.",
                "file_link",
                &[],
            )));
        }
        if stat.is_some() {
            let mode = files::rights(target, &path)
                .await
                .map_or(0o644, |rights| mounted_mode(&rights));
            modes.insert(index, mode);
        }
    }
    Ok(modes)
}

/// The permission bits for a mount that replaces a file with `rights`.
///
/// Kubernetes gives the mounted file to root. So the bits of an owner or a group that isn't root
/// go to everyone, or the program could not read its own file.
const fn mounted_mode(rights: &Rights) -> i32 {
    let mut mode = rights.mode & 0o777;
    if rights.owner != 0 {
        mode |= (rights.mode >> 6) & 0o5;
    }
    if rights.group != 0 {
        mode |= (rights.mode >> 3) & 0o5;
    }
    mode.cast_signed()
}

#[expect(
    clippy::disallowed_methods,
    reason = "the reviewed JSON Patch or creation holds the placeholder"
)]
pub(super) fn fill(
    target: &Target,
    write: &mut Write,
    change: Option<&Change>,
) -> Result<(), ApiError> {
    let invalid = || {
        ApiError::from(Problem::new(
            Kind::BadRequest,
            "Couldn't find the secret file in this change.",
        ))
    };
    let Some(Change::KeepFile {
        content,
        secret: true,
        ..
    }) = change
    else {
        return Err(invalid());
    };
    if target.kind != "Secret" || target.api_version != "v1" || target.plural != "secrets" {
        return Err(invalid());
    }
    let slot = match write {
        Write::Create { body, .. } => body.pointer_mut("/data/file"),
        Write::Patch { operations, .. } => operations
            .iter_mut()
            .find(|op| op["op"] == "add" && op["path"] == "/data/file")
            .and_then(|op| op.get_mut("value")),
        Write::MergePatch { .. }
        | Write::Delete { .. }
        | Write::Apply { .. }
        | Write::EphemeralContainers { .. } => None,
    }
    .ok_or_else(invalid)?;
    *slot = STANDARD
        .encode(content.bytes().map_err(super::plan_problem)?)
        .into();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_can_still_read_and_run_a_file_that_now_belongs_to_root() {
        let mode = |owner, group, mode| mounted_mode(&Rights { owner, group, mode });
        assert_eq!(mode(1000, 1000, 0o600), 0o604);
        assert_eq!(mode(1000, 1000, 0o700), 0o705);
        assert_eq!(mode(0, 1000, 0o640), 0o644);
        assert_eq!(mode(0, 0, 0o600), 0o600);
        assert_eq!(mode(0, 0, 0o4755), 0o755);
    }
}
