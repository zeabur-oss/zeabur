//! Zeabur in a cluster, end to end, on the development cluster: installed from its chart with
//! Zeabur Identity, used in a browser (`web/e2e/full`), checked from outside (`installed`),
//! measured when idle and removed again.

#[cfg(test)]
mod installed;
mod memory;
mod removal;

use std::fs;
use std::process::Output;
use std::time::{Duration, Instant};

use crate::dev_cluster::cluster::NODE;
use crate::dev_cluster::{self, DevCluster, Profile, Up};
use crate::output;
use crate::process::{BUILD, QUICK};

/// The project the browser opens (`web/e2e/manifests/talker.yaml`).
const PROJECT: &str = "zeabur-e2e";
/// The image the tests deploy.
const WHOAMI: &str = "traefik/whoami:v1.10.3";
/// The limit of the browser tests, past their own `globalTimeout`
/// (`web/playwright.full.config.ts`).
const BROWSER: Duration = Duration::from_mins(70);

/// Brings the cluster up, runs every check and deletes it. `ZEABUR_E2E_KEEP` keeps the cluster,
/// with Zeabur, and skips the removal check.
pub(crate) fn run(options: &Up) -> Result<(), String> {
    let dev = DevCluster::new();
    let keep = std::env::var_os("ZEABUR_E2E_KEEP").is_some_and(|value| !value.is_empty());
    let result = dev_cluster::up(options).and_then(|()| check(&dev, options.profile, keep));
    if result.is_err() {
        context(&dev);
    }
    if keep {
        return result;
    }
    let down = dev_cluster::down();
    result.and(down)
}

pub(crate) fn print_idle_memory() -> Result<(), String> {
    output::say(&memory::idle(&DevCluster::new(), Instant::now())?.to_string());
    Ok(())
}

fn check(dev: &DevCluster, profile: Profile, keep: bool) -> Result<(), String> {
    dev_cluster::images::mirror(dev, WHOAMI)?;
    dev.cmd(dev.root.join("scripts/e2e-browser.sh"), BROWSER)
        .env("ZEABUR_E2E_IMAGE", WHOAMI)
        .run()?;
    let last_used = Instant::now();
    restarted(dev)?;
    from_outside(dev, profile)?;

    let memory = memory::idle(dev, last_used)?;
    dev.write(
        "measurements.json",
        &format!("{}\n", serde_json::json!({ "pod_anonymous_bytes": memory })),
    )?;
    memory::within_budget(memory)?;

    if keep { Ok(()) } else { removal::check(dev) }
}

/// The restart the browser confirmed reached the cluster.
fn restarted(dev: &DevCluster) -> Result<(), String> {
    let at = dev
        .kubectl()
        .args(["-n", PROJECT, "get", "deployment/talker", "-o"])
        .arg(r"jsonpath={.spec.template.metadata.annotations.kubectl\.kubernetes\.io/restartedAt}")
        .read()?;
    if at.is_empty() {
        return Err("deployment/talker was not restarted".to_owned());
    }
    Ok(())
}

/// Runs the tests of `installed`; those of `installed::builds` need the full profile.
fn from_outside(dev: &DevCluster, profile: Profile) -> Result<(), String> {
    let filter = if profile == Profile::Full {
        dev.cmd("cargo", BUILD)
            .args(["build", "--locked", "--no-default-features"])
            .args(["-p", "zeaburctl"])
            .current_dir(&dev.root)
            .run()?;
        "test(/^e2e::installed::/)"
    } else {
        "test(/^e2e::installed::/) - test(/^e2e::installed::builds::/)"
    };
    dev.cmd("cargo", BUILD)
        .args(["nextest", "run", "--locked", "-p", "xtask"])
        .args(["--run-ignored", "only", "--no-fail-fast", "-E", filter])
        .current_dir(&dev.root)
        .run()
}

/// Prints what explains a failure, since the cluster is gone by the time anyone reads the log.
fn context(dev: &DevCluster) {
    if !dev.kubeconfig().exists() {
        return;
    }
    dev.kubectl()
        .args(["get", "pods,events", "-A", "-o", "wide"])
        .report();
    // A refused connection inside the cluster: kube-proxy rejects one to a Service with no ready
    // endpoint, and k3s' network policy controller one to a pod no NetworkPolicy lets it reach.
    dev.kubectl()
        .args(["get", "endpointslices,networkpolicies", "-A", "-o", "wide"])
        .report();
    dev.kubectl()
        .args(["get", "pods", "-A", "-o"])
        .arg(r#"jsonpath={range .items[*]}{.metadata.namespace}/{.metadata.name} Ready={range .status.conditions[?(@.type=="Ready")]}{.status} since {.lastTransitionTime}{end}{"\n"}{end}"#)
        .report();
    for (what, output) in [
        (
            "REJECT rules, with packet and byte counts",
            docker(dev, &["exec", NODE, "iptables-save", "-c"])
                .map(|output| matching(&output, &["REJECT"])),
        ),
        (
            "network policies and kube-proxy in the k3s log",
            docker(dev, &["logs", NODE])
                .map(|output| matching(&output, &["netpol", "network policy", "proxier"])),
        ),
    ] {
        output::error(&format!("{what}:\n{}", output.unwrap_or_else(|e| e)));
    }
    for (namespace, name) in [("zeabur", "zeabur"), ("zeabur-identity", "zeabur-identity")] {
        dev.kubectl()
            .args(["-n", namespace, "logs", "--tail=200"])
            .arg(format!("deploy/{name}"))
            .report();
    }
    for result in fs::read_dir(dev.state.join("results"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if let Ok(page) = fs::read_to_string(result.path().join("error-context.md")) {
            output::error(&page);
        }
    }
}

fn docker(dev: &DevCluster, args: &[&str]) -> Result<Output, String> {
    dev.cmd("docker", QUICK).args(args).output()
}

/// The last 50 lines of `output` that contain one of `words`, in any case.
fn matching(output: &Output, words: &[&str]) -> String {
    let text = [output.stdout.as_slice(), output.stderr.as_slice()].concat();
    let text = String::from_utf8_lossy(&text);
    let mut lines: Vec<&str> = text
        .lines()
        .filter(|line| {
            let line = line.to_lowercase();
            words.iter().any(|word| line.contains(&word.to_lowercase()))
        })
        .collect();
    let kept = lines.split_off(lines.len().saturating_sub(50));
    kept.join("\n")
}
