//! The memory of Zeabur's idle pod.

use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::dev_cluster::DevCluster;
use crate::output;

/// Zeabur's budget when idle (`deploy/chart/zeabur/values.yaml`).
const BUDGET: u64 = 30 * MIB;
const MIB: u64 = 1024 * 1024;
/// Traefik closes a browser's idle connection to Zeabur after 90 seconds. Until then the
/// connections hold about 14 MiB.
const CONNECTIONS: Duration = Duration::from_secs(100);
/// How long a pod over the budget has to get within it.
const LIMIT: Duration = Duration::from_mins(1);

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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MemoryStats {
    /// When the kubelet read it: it answers with the same reading for several seconds.
    time: String,
    rss_bytes: u64,
}

/// The anonymous memory in bytes of Zeabur's pod, which is what Zeabur allocates, once no browser
/// has used it since `last_used` and it is within the budget; its last reading when that does not
/// happen in time. The working set adds the page cache of the executable's mapped pages, which the
/// kernel charges to the pod or not by which process read them first, so the same build reads 0 to
/// 30 MiB more from run to run.
pub(crate) fn idle(dev: &DevCluster, last_used: Instant) -> Result<u64, String> {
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
    let memory = || of_pod(&read(&["get", "--raw", &summary])?, &pod);

    let idle = last_used + CONNECTIONS;
    thread::sleep(idle.saturating_duration_since(Instant::now()));
    let before = memory()?.time;
    let deadline = Instant::now() + LIMIT;
    loop {
        thread::sleep(Duration::from_secs(5));
        let reading = memory()?;
        let bytes = reading.rss_bytes;
        if (reading.time != before && bytes <= BUDGET) || Instant::now() >= deadline {
            output::error(&format!(
                "idle memory: {} KiB of {} KiB",
                bytes / 1024,
                BUDGET / 1024
            ));
            return Ok(bytes);
        }
    }
}

pub(crate) fn within_budget(bytes: u64) -> Result<(), String> {
    if bytes > BUDGET {
        return Err(format!(
            "idle anonymous memory, {bytes} bytes, is over {BUDGET}"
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{BUDGET, of_pod, within_budget};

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
