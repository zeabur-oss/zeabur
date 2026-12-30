//! Edits of a `Dragonfly`'s spec.

use serde::{Deserialize, Serialize};
use zeabur_model::kernel::quantity::{bytes, millicores};

use crate::changes::Edit;
use crate::databases::{Database, Shape};
use crate::merge_patch::{Json, Object};

/// The memory each thread needs.
const THREAD_MIB: u64 = 256;

/// The flags Zeabur sets from the size.
const OWN: [&str; 3] = ["--proactor_threads=", "--maxmemory=", "--version_check="];

/// The flags that set Dragonfly's threads and `maxmemory` from the limits.
///
/// Dragonfly runs a thread per CPU of its limit, else per CPU of the node, and each thread needs
/// 256 MiB of `maxmemory`. The CPU limit sets the threads; without one, the memory limit holds
/// 80% of 256 MiB for each thread.
/// <https://github.com/dragonflydb/dragonfly/blob/main/src/server/dfly_main.cc>
#[must_use]
pub fn args(cpu: Option<&str>, memory: Option<&str>) -> Vec<String> {
    let threads = cpu.and_then(millicores).filter(|m| *m > 0).map_or_else(
        || (memory.and_then(bytes).unwrap_or_default() * 4 / 5 / (THREAD_MIB << 20)).max(1),
        |millicores| millicores.div_ceil(1000),
    );
    vec![
        format!("--proactor_threads={threads}"),
        format!("--maxmemory={}mb", threads * THREAD_MIB),
        "--version_check=false".to_owned(),
    ]
}

/// The fields of a `Dragonfly`'s spec Zeabur edits; the others stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreEdit {
    /// How many instances it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicas: Option<i64>,
    /// What each instance asks for and may use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<Json>,
    /// Dragonfly's flags.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<Vec<String>>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// The store with `members`, and with `resources` and the flags that follow from their limits
/// when given; other flags stay.
pub fn reshape(
    spec: &mut StoreEdit,
    members: i64,
    resources: Option<(Json, Option<&str>, Option<&str>)>,
) {
    spec.replicas = Some(members);
    if let Some((resources, cpu, memory)) = resources {
        let kept = spec
            .args
            .take()
            .unwrap_or_default()
            .into_iter()
            .filter(|arg| !OWN.iter().any(|own| arg.starts_with(own)));
        spec.args = Some(kept.chain(args(cpu, memory)).collect());
        spec.resources = Some(resources);
    }
}

/// [`reshape`] of `database`. Its storage stays: the operator keeps its claim template.
pub(crate) fn resized(database: &Database, shape: Shape<'_>) -> Edit {
    let limit = |resource| Some(shape.limits?.get(resource)?.as_str());
    let resources = shape.resources.map(|r| (r, limit("cpu"), limit("memory")));
    database.edit(|spec| reshape(spec, shape.members, resources))
}

#[cfg(test)]
mod tests {
    use serde_json::{from_value, json};

    use super::*;

    #[test]
    fn threads_follow_the_cpu_limit_else_the_memory_limit() {
        assert_eq!(
            args(Some("1500m"), Some("1Gi")),
            [
                "--proactor_threads=2",
                "--maxmemory=512mb",
                "--version_check=false"
            ]
        );
        assert_eq!(args(None, Some("1Gi"))[0], "--proactor_threads=3");
        assert_eq!(args(None, Some("256Mi"))[0], "--proactor_threads=1");
    }

    #[test]
    fn reshaping_replaces_only_the_size_flags() {
        let mut spec: StoreEdit = from_value(json!({
            "replicas": 1,
            "args": ["--proactor_threads=1", "--dbfilename=dump", "--maxmemory=256mb"],
        }))
        .unwrap();
        reshape(
            &mut spec,
            2,
            Some((json!({"limits": {"cpu": "2"}}), Some("2"), None)),
        );
        assert_eq!(spec.replicas, Some(2));
        assert_eq!(
            spec.args.unwrap(),
            [
                "--dbfilename=dump",
                "--proactor_threads=2",
                "--maxmemory=512mb",
                "--version_check=false",
            ]
        );
    }
}
