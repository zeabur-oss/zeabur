//! Removing Zeabur leaves the cluster as it was before the installation.

use std::fs;
use std::time::Duration;

use super::PROJECT;
use crate::dev_cluster::{DevCluster, snapshot};
use crate::process::{Cmd, QUICK, wait_for};

/// How long each removal may take.
const TIMEOUT: Duration = Duration::from_mins(3);

/// Removes a chart install as `docs/leave/uninstall.mdx` does, then compares the cluster with the
/// snapshot `dev-cluster up` took.
pub(crate) fn check(dev: &DevCluster) -> Result<(), String> {
    let gone =
        |namespace: &str, command: Cmd| command.quiet().inspect_err(|_| dev.diagnose(namespace));
    let timeout = "--timeout=180s";
    let kubectl = || dev.cmd("kubectl", TIMEOUT + QUICK);
    gone(
        "zeabur",
        dev.cmd("helm", TIMEOUT + QUICK).args([
            "uninstall",
            "zeabur",
            "-n",
            "zeabur",
            "--wait",
            timeout,
        ]),
    )?;
    let delete =
        |namespace: &str| kubectl().args(["delete", "namespace", namespace, "--wait", timeout]);
    gone("zeabur", delete("zeabur"))?;
    for namespace in ["zeabur-terminals", "zeabur-api-tokens"] {
        gone(
            namespace,
            kubectl()
                .args(["wait", "--for=delete", timeout])
                .arg(format!("namespace/{namespace}")),
        )?;
    }
    dev.kubectl()
        .args(["delete", "rolebindings,clusterrolebindings", "-A", "--wait"])
        .args([
            "-l",
            "app.kubernetes.io/managed-by=zeabur,zeabur.com/member",
        ])
        .quiet()?;
    // The chart keeps the S3 destinations' namespace on purpose; the project's name is the
    // person's.
    gone("zeabur-s3-destinations", delete("zeabur-s3-destinations"))?;
    dev.kubectl()
        .args(["annotate", "namespace", PROJECT, "zeabur.com/display-name-"])
        .quiet()?;
    // Zeabur Builder keeps a buildkitd, with its cache volume, for every namespace that built
    // something. The project stays, so its builds' daemon goes here (full profile only).
    if dev
        .kubectl()
        .args(["get", "namespace", "builder-system"])
        .attempt()
    {
        gone(
            "builder-system",
            kubectl()
                .args(["-n", "builder-system", "delete", "statefulset"])
                .arg(format!("buildkitd-{PROJECT}"))
                .args(["--ignore-not-found", "--wait", timeout]),
        )?;
    }

    let path = dev.state.join("before.txt");
    let before =
        fs::read_to_string(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    // A volume's PersistentVolume goes after its claim, when the provisioner has cleaned the disk.
    wait_for(
        "the cluster to be as it was before the installation",
        TIMEOUT,
        || match difference(&before, &snapshot::take(dev)?) {
            same if same.is_empty() => Ok(()),
            changed => Err(format!("\n{changed}")),
        },
    )
    .inspect_err(|_| {
        dev.kubectl()
            .args(["get", "persistentvolumes", "-o", "wide"])
            .report();
    })
}

/// The lines only `before` has, after `-`, and those only `after` has, after `+`.
fn difference(before: &str, after: &str) -> String {
    let only = |mark: char, text: &str, other: &str| -> Vec<String> {
        text.lines()
            .filter(|line| !other.lines().any(|kept| kept == *line))
            .map(|line| format!("{mark} {line}"))
            .collect()
    };
    [only('-', before, after), only('+', after, before)]
        .concat()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::difference;

    #[test]
    fn a_difference_names_what_went_and_what_was_left() {
        assert_eq!(difference("a\nb\n", "a\nb\n"), "");
        assert_eq!(difference("a\nb\n", "b\nc\n"), "- a\n+ c");
    }
}
