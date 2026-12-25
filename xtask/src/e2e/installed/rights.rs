//! Zeabur's and Zeabur Proxy's own rights: none beyond what any service account has, except
//! Zeabur's pods in the terminal namespace and its catalog `ConfigMap`.

use crate::dev_cluster::DevCluster;
use crate::e2e::PROJECT;
use crate::process::Cmd;

/// `kubectl auth can-i` as a service account of Zeabur's namespace. kubectl adds no groups to
/// `--as`; these are the ones a service account's token carries.
fn can_i(dev: &DevCluster, account: &str) -> Cmd {
    dev.kubectl()
        .args(["auth", "can-i"])
        .arg(format!("--as=system:serviceaccount:zeabur:{account}"))
        .args([
            "--as-group=system:serviceaccounts",
            "--as-group=system:serviceaccounts:zeabur",
            "--as-group=system:authenticated",
        ])
}

/// `yes` or `no`; kubectl exits with 1 for `no`.
fn answer(dev: &DevCluster, account: &str, right: &[&str]) -> String {
    let output = can_i(dev, account).args(right).output().unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn rights(dev: &DevCluster, account: &str, namespace: &str) -> Vec<String> {
    let mut rights: Vec<String> = can_i(dev, account)
        .args(["--list", "-n", namespace])
        .read()
        .unwrap()
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        // deploy/chart/zeabur/templates/catalog.yaml
        .filter(|right| right != "configmaps [] [zeabur-catalog] [get patch]")
        .collect();
    rights.sort();
    rights
}

#[test]
#[ignore = "needs an installed Zeabur (cargo xtask e2e)"]
fn zeabur_and_its_proxy_have_no_rights_beyond_the_defaults() {
    let dev = DevCluster::new();
    for account in ["zeabur", "zeabur-proxy"] {
        assert_eq!(answer(&dev, account, &["impersonate", "users"]), "no");
        for namespace in ["zeabur", "default", PROJECT, "kube-system"] {
            // A name no object has stands for a fresh service account.
            assert_eq!(
                rights(&dev, account, namespace),
                rights(&dev, "zeabur-e2e-fresh", namespace),
                "{account} in {namespace}"
            );
        }
    }
}

#[test]
#[ignore = "needs an installed Zeabur (cargo xtask e2e)"]
fn zeabur_manages_only_pods_in_the_terminal_namespace() {
    let dev = DevCluster::new();
    for (verb, resource, expected) in [
        ("create", "pods", "yes"),
        ("create", "pods/exec", "yes"),
        ("delete", "pods", "yes"),
        ("patch", "pods", "no"),
        ("create", "secrets", "no"),
        ("create", "rolebindings", "no"),
    ] {
        assert_eq!(
            answer(&dev, "zeabur", &[verb, resource, "-n", "zeabur-terminals"]),
            expected,
            "{verb} {resource}"
        );
    }
}
