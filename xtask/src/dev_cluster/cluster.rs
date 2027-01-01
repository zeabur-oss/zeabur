//! The k3d cluster, its Traefik and its DNS.

use std::collections::BTreeMap;
use std::env;
use std::net::Ipv4Addr;
use std::time::Duration;

use k8s_openapi::api::core::v1::ConfigMap;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;

use super::{DevCluster, IDENTITY_HOST, ZEABUR_HOST, images, registries};
use crate::output;
use crate::process::{INSTALL, QUICK, wait_for};

pub(crate) const NAME: &str = "zeabur-dev";
pub(crate) const NODE: &str = "k3d-zeabur-dev-server-0";
/// The registry k3d starts with the cluster: images are pushed to it from the host
/// (`127.0.0.1:<port>`) and the node pulls them as `REGISTRY_HOST/<path>`.
pub(crate) const REGISTRY_CONTAINER: &str = "zeabur-dev-registry";
pub(crate) const REGISTRY_HOST: &str = "zeabur-dev-registry:5000";
pub(crate) const AUTHN_VOLUME: &str = "zeabur-dev-authn";
/// Where the node reads Zeabur Identity's `AuthenticationConfiguration`.
pub(crate) const AUTHN_DIR: &str = "/etc/rancher/k3s/zeabur-identity";
const K3S_IMAGE: &str = "rancher/k3s:v1.37.4-k3s1";
/// kube-apiserver starts with no issuer.
const NO_ISSUER: &str = "apiVersion: apiserver.config.k8s.io/v1
kind: AuthenticationConfiguration
anonymous:
  enabled: false
jwt: []
";

pub(crate) fn exists(dev: &DevCluster) -> bool {
    dev.cmd("k3d", QUICK)
        .args(["cluster", "get", NAME])
        .attempt()
}

/// Loads `br_netfilter` before k3s starts, which the node's container cannot do.
///
/// Otherwise the kernel loads it for the first iptables rule with `-m physdev`, one of k3s'
/// network policy controller, while that rule holds the lock of nftables [physdev]. Loading waits
/// for the lock of the network devices, whose holder, a pod's network being set up, waits for the
/// lock of nftables [event]. Then no pod starts or stops any more (#1681).
///
/// [physdev]: https://github.com/torvalds/linux/blob/v7.0/net/netfilter/xt_physdev.c#L110
/// [event]: https://github.com/torvalds/linux/blob/v7.0/net/netfilter/nft_chain_filter.c#L415
fn load_br_netfilter(dev: &DevCluster) {
    if let Err(e) = dev
        .cmd("sudo", QUICK)
        .args(["-n", "modprobe", "br_netfilter"])
        .probe()
    {
        output::say(&format!(
            "br_netfilter is not loaded, so pods may hang while k3s starts: {e}"
        ));
    }
}

/// Creates the cluster unless it runs, and writes its kubeconfig.
pub(crate) fn create(dev: &DevCluster) -> Result<(), String> {
    if !exists(dev) {
        load_br_netfilter(dev);
        let mirrors =
            registries::parse_mirrors(&env::var("ZEABUR_REGISTRY_MIRRORS").unwrap_or_default())?;
        let registries = dev.write("registries.yaml", &registries::render(&mirrors))?;
        // kube-apiserver re-reads the file by path. It lives in a Docker volume, so this also
        // works where xtask runs in a container.
        dev.cmd("docker", QUICK)
            .args(["volume", "rm", "-f", AUTHN_VOLUME])
            .quiet()?;
        dev.cmd("docker", QUICK)
            .args(["volume", "create", AUTHN_VOLUME])
            .quiet()?;
        dev.cmd("docker", INSTALL)
            .args(["run", "--rm", "-i", "-v"])
            .arg(format!("{AUTHN_VOLUME}:/authn"))
            .args([images::BUSYBOX, "sh", "-c", "cat >/authn/authn.yaml"])
            .input(NO_ISSUER)
            .quiet()?;
        let k3s_image = env::var("K3S_IMAGE")
            .ok()
            .filter(|image| !image.is_empty())
            .unwrap_or_else(|| K3S_IMAGE.to_owned());
        // No k3d load balancer: port 443 maps straight onto the server node, on loopback only.
        // Every client is on this machine (`*.localhost`, or an SSH tunnel to a VM), and a
        // socket another process holds on port 443 of another address does not stop the bind.
        dev.cmd("k3d", INSTALL)
            .args(["cluster", "create", NAME, "--image", &k3s_image, "--no-lb"])
            .args(["--wait", "--timeout", "300s"])
            .args([
                "--kubeconfig-update-default=false",
                "--kubeconfig-switch-context=false",
            ])
            .args(["--api-port", "127.0.0.1:random"])
            // k3d ignores an IP address here, but not a host name.
            .arg("--registry-create")
            .arg(format!("{REGISTRY_CONTAINER}:localhost:random"))
            .arg("--registry-config")
            .arg(registries)
            .arg("--volume")
            .arg(format!("{AUTHN_VOLUME}:{AUTHN_DIR}@server:0"))
            .arg("--k3s-arg")
            .arg(format!(
                "--kube-apiserver-arg=authentication-config={AUTHN_DIR}/authn.yaml@server:0"
            ))
            .args(["--port", "127.0.0.1:443:443@server:0:direct"])
            .run()
            .inspect_err(|_| report_port_443(dev))
            .map_err(|e| format!("creating the cluster: {e}"))?;
        if cfg!(target_os = "macos") {
            point_host_name_at_this_machine(dev)?;
        }
    }
    let kubeconfig = dev
        .cmd("k3d", QUICK)
        .args(["kubeconfig", "get", NAME])
        .read()?;
    dev.write("kubeconfig", &kubeconfig).map(drop)
}

/// Gives `host.k3d.internal` the address at which Docker's containers reach this machine.
///
/// k3d takes the gateway of the cluster's network unless it knows the Docker runtime. On macOS that
/// gateway is the VM Docker runs in. This changes the two files k3d writes the name to: the node's
/// `/etc/hosts`, and the manifest of `CoreDNS` for the pods, which k3s applies again by itself.
fn point_host_name_at_this_machine(dev: &DevCluster) -> Result<(), String> {
    let hosts = dev
        .cmd("docker", QUICK)
        .args(["run", "--rm", "--add-host", "machine:host-gateway"])
        .args([images::BUSYBOX, "cat", "/etc/hosts"])
        .read()?;
    let ip: Ipv4Addr = hosts
        .lines()
        .filter_map(|line| line.split_once(char::is_whitespace))
        .filter(|(_, name)| name.trim() == "machine")
        .find_map(|(ip, _)| ip.parse().ok())
        .ok_or_else(|| format!("Docker gave no IPv4 address for host-gateway: {hosts}"))?;
    // Docker mounts /etc/hosts, so `sed -i` cannot replace it.
    dev.cmd("docker", QUICK)
        .args(["exec", NODE, "sh", "-ec"])
        .arg(format!(
            r#"for file in /etc/hosts /var/lib/rancher/k3s/server/manifests/coredns.yaml; do
                 changed=$(sed -E 's/[0-9.]+ host\.k3d\.internal/{ip} host.k3d.internal/' "$file")
                 printf '%s\n' "$changed" >"$file"
               done"#
        ))
        .quiet()
}

/// Prints the sockets on this machine's port 443 and the containers, since k3d says only that the
/// port is in use. The processes show where `sudo` needs no password.
fn report_port_443(dev: &DevCluster) {
    let ss = ["ss", "-tanpe", "( sport = :443 )"];
    if dev.cmd("sudo", QUICK).args(["-n", "true"]).attempt() {
        dev.cmd("sudo", QUICK).arg("-n").args(ss).report();
    } else {
        dev.cmd(ss[0], QUICK).args(&ss[1..]).report();
    }
    dev.cmd("docker", QUICK).args(["ps", "-a"]).report();
}

pub(crate) fn traefik(dev: &DevCluster) -> Result<(), String> {
    wait_for("Traefik to be installed", Duration::from_secs(300), || {
        dev.kubectl()
            .args(["-n", "kube-system", "get", "deployment/traefik"])
            .probe()
            .map(drop)
    })
    .inspect_err(|_| dev.diagnose("kube-system"))?;
    dev.rollout(
        "kube-system",
        "deployment/traefik",
        Duration::from_secs(300),
    )
}

/// Both host names resolve to Traefik in the cluster too, so Zeabur reaches Zeabur Identity at
/// its public URL (<https://docs.k3s.io/networking/networking-services#coredns>).
pub(crate) fn resolve_hosts(dev: &DevCluster) -> Result<(), String> {
    let rewrite = |host: &str| {
        format!("rewrite name exact {host} traefik.kube-system.svc.cluster.local answer auto\n")
    };
    dev.apply_object(&ConfigMap {
        metadata: ObjectMeta {
            name: Some("coredns-custom".to_owned()),
            namespace: Some("kube-system".to_owned()),
            ..ObjectMeta::default()
        },
        data: Some(BTreeMap::from([(
            "zeabur-dev.override".to_owned(),
            rewrite(IDENTITY_HOST) + &rewrite(ZEABUR_HOST),
        )])),
        ..ConfigMap::default()
    })?;
    dev.kubectl()
        .args([
            "-n",
            "kube-system",
            "rollout",
            "restart",
            "deployment/coredns",
        ])
        .quiet()?;
    dev.rollout(
        "kube-system",
        "deployment/coredns",
        Duration::from_secs(120),
    )?;
    wait_for(
        &format!("{IDENTITY_HOST} to resolve in the cluster"),
        Duration::from_secs(120),
        || resolves(dev),
    )
    .inspect_err(|_| dev.diagnose("default"))?;
    dev.kubectl()
        .args(["delete", "pod", "dns-check", "--timeout=60s"])
        .quiet()
}

/// A pod per try, read through its log: `kubectl run --rm -i` may fail to attach to a pod that
/// has already ended and then leaves it behind.
fn resolves(dev: &DevCluster) -> Result<(), String> {
    dev.kubectl()
        .args([
            "delete",
            "pod",
            "dns-check",
            "--ignore-not-found",
            "--timeout=60s",
        ])
        .probe()?;
    dev.kubectl()
        .args(["run", "dns-check", "--restart=Never"])
        .args(["--image", images::BUSYBOX])
        .args(["--", "nslookup", IDENTITY_HOST])
        .probe()?;
    dev.kubectl()
        .args(["wait", "pod/dns-check", "--timeout=60s"])
        .arg("--for=jsonpath={.status.phase}=Succeeded")
        .probe()?;
    let log = dev.kubectl().args(["logs", "dns-check"]).probe()?;
    if log
        .lines()
        .any(|line| line.starts_with("Name:") && line.contains(IDENTITY_HOST))
    {
        Ok(())
    } else {
        Err(format!("nslookup answered: {}", log.trim()))
    }
}
