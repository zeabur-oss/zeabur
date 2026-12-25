//! The memory of Zeabur's idle pod.

use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::dev_cluster::DevCluster;
use crate::output;

/// Zeabur's budget when idle (`deploy/chart/zeabur/values.yaml`).
const BUDGET: u64 = 30 * MIB;
const MIB: u64 = 1024 * 1024;
/// How many readings in a row, and how close to each other, make a stable one.
const READINGS: usize = 3;
const SPREAD: u64 = MIB / 4;
/// The keep-alive connections the browser tests leave hold memory until the proxy closes them,
/// after 90 seconds.
const LIMIT: Duration = Duration::from_mins(3);

/// The kubelet's Summary API, `/stats/summary`.
#[derive(Debug, Deserialize)]
struct Summary {
    pods: Vec<PodStats>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PodStats {
    pod_ref: PodReference,
    memory: Option<MemoryStats>,
}

#[derive(Debug, Deserialize)]
struct PodReference {
    name: String,
    namespace: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MemoryStats {
    /// When the kubelet read it: it answers with the same reading for several seconds.
    time: String,
    rss_bytes: u64,
}

/// The anonymous memory in bytes of Zeabur's pod, which is what Zeabur allocates, once it is stable
/// within the budget; its last reading when that does not happen in time. The working set adds the
/// page cache of the executable's mapped pages, which the kernel charges to the pod or not by which
/// process read them first, so the same build reads 0 to 30 MiB more from run to run.
pub(crate) fn idle(dev: &DevCluster) -> Result<u64, String> {
    let read = |args: &[&str]| dev.kubectl().args(args).read();
    let pod = read(&[
        "-n",
        "zeabur",
        "get",
        "pods",
        "-l",
        "app.kubernetes.io/name=zeabur",
        "-o",
        "jsonpath={.items[0].metadata.name}",
    ])?;
    let node = read(&["get", "nodes", "-o", "jsonpath={.items[0].metadata.name}"])?;
    let summary = format!("/api/v1/nodes/{node}/proxy/stats/summary");

    let deadline = Instant::now() + LIMIT;
    let mut readings: Vec<MemoryStats> = Vec::new();
    loop {
        let reading = of_pod(&read(&["get", "--raw", &summary])?, &pod)?;
        if readings.last().is_none_or(|last| last.time != reading.time) {
            readings.push(reading);
        }
        let last = readings.last().map_or(0, |reading| reading.rss_bytes);
        if (stable(&readings) && last <= BUDGET) || Instant::now() >= deadline {
            output::error(&format!(
                "idle memory: {last} bytes ({} KiB of {} KiB), reading {}",
                last / 1024,
                BUDGET / 1024,
                readings.len()
            ));
            return Ok(last);
        }
        thread::sleep(Duration::from_secs(5));
    }
}

pub(crate) fn within_budget(bytes: u64) -> Result<(), String> {
    if bytes > BUDGET {
        return Err(format!(
            "idle anonymous memory, {bytes} bytes, is over {BUDGET} after {LIMIT:?}"
        ));
    }
    Ok(())
}

fn of_pod(summary: &str, pod: &str) -> Result<MemoryStats, String> {
    let summary: Summary =
        serde_json::from_str(summary).map_err(|e| format!("reading the kubelet's summary: {e}"))?;
    summary
        .pods
        .into_iter()
        .find(|stats| stats.pod_ref.namespace == "zeabur" && stats.pod_ref.name == pod)
        .and_then(|stats| stats.memory)
        .ok_or_else(|| format!("the kubelet reported no memory for pod {pod}"))
}

fn stable(readings: &[MemoryStats]) -> bool {
    let Some(last) = readings.last_chunk::<READINGS>() else {
        return false;
    };
    let bytes = last.each_ref().map(|reading| reading.rss_bytes);
    let low = bytes.iter().min();
    let high = bytes.iter().max();
    low.zip(high)
        .is_some_and(|(low, high)| high - low <= SPREAD)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{BUDGET, MIB, MemoryStats, of_pod, stable, within_budget};

    fn readings(mib: &[u64]) -> Vec<MemoryStats> {
        (0..)
            .zip(mib)
            .map(|(at, mib)| MemoryStats {
                time: format!("2026-12-25T00:00:{at:02}Z"),
                rss_bytes: mib * MIB,
            })
            .collect()
    }

    #[test]
    fn memory_is_stable_after_three_close_readings() {
        assert!(!stable(&readings(&[14, 14])));
        assert!(!stable(&readings(&[20, 14, 14])));
        assert!(stable(&readings(&[20, 14, 14, 14])));
    }

    #[test]
    fn more_than_the_budget_fails() {
        within_budget(BUDGET).unwrap();
        assert!(within_budget(BUDGET + 1).is_err());
    }

    #[test]
    fn the_reading_is_the_pods_own() {
        let memory = |bytes: u64| json!({"time": "t", "rssBytes": bytes, "workingSetBytes": 9});
        let summary = json!({"pods": [
            {"podRef": {"name": "zeabur-1", "namespace": "other"}, "memory": memory(1)},
            {"podRef": {"name": "zeabur-1", "namespace": "zeabur"}, "memory": memory(2)},
            {"podRef": {"name": "new", "namespace": "zeabur"}},
        ]})
        .to_string();
        assert_eq!(of_pod(&summary, "zeabur-1").unwrap().rss_bytes, 2);
        assert!(of_pod(&summary, "new").is_err());
    }
}
