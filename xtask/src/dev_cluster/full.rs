//! The full profile: the components Zeabur works with, and Zeabur Builder from source.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::Serialize;

use super::cluster::REGISTRY_HOST;
use super::{DevCluster, ZOT_CA, ZOT_HOST, ZOT_IP, catalog, cluster, images};
use crate::process::{BUILD, INSTALL, QUICK, wait_for};

const BUILDER_IMAGES: [&str; 3] = ["builder", "builder-job", "builder-railpack"];

/// The full profile's components, downloaded and built.
#[derive(Debug)]
pub(crate) struct Prepared {
    operators: Vec<catalog::Script>,
    zot: catalog::Script,
    builder: Builder,
}

/// Zeabur Builder's images, tagged for the cluster's registry, and its chart.
#[derive(Debug)]
struct Builder {
    images: Vec<String>,
    tag: String,
    chart: PathBuf,
}

/// Downloads the full profile's charts and builds Zeabur Builder; `builder_src` is a working tree
/// of Zeabur Builder, or `None` for the pinned commit.
pub(crate) fn prepare(dev: &DevCluster, builder_src: Option<&Path>) -> Result<Prepared, String> {
    let stop_at = catalog::stop_at_from_env();
    let operators = [
        ("cloudnative-pg", "cnpg-system"),
        ("percona-mongodb", "psmdb-operator"),
        ("moco", "moco-system"),
        ("mariadb-operator", "mariadb-operator"),
        ("keel", "keel"),
    ]
    .into_iter()
    .map(|(component, namespace)| {
        catalog::prepare(dev, component, namespace, &[], stop_at.as_deref())
    })
    .collect::<Result<_, _>>()?;
    // zot from Zeabur Builder's component, with the fixed ClusterIP the node's mirror points at.
    let zot = catalog::prepare(
        dev,
        "zeabur-builder",
        "zot",
        &[&format!("zot:service.clusterIP={ZOT_IP}")],
        Some("builder"),
    )?;
    Ok(Prepared {
        operators,
        zot,
        builder: build_builder(dev, builder_src)?,
    })
}

/// Installs the full profile's components.
pub(crate) fn install(dev: &DevCluster, prepared: &Prepared) -> Result<(), String> {
    // The ClusterIssuer local access names, signing with this cluster's CA.
    let tls = dev.tls();
    dev.apply_created(
        "cert-manager",
        &[
            "secret",
            "tls",
            "zeabur-local-ca",
            &format!("--cert={}", tls.join("ca.crt").display()),
            &format!("--key={}", tls.join("ca.key").display()),
        ],
    )?;
    dev.apply_object(&ClusterIssuer {
        api_version: "cert-manager.io/v1",
        kind: "ClusterIssuer",
        metadata: ObjectMeta {
            name: Some("zeabur-local-ca".to_owned()),
            ..ObjectMeta::default()
        },
        spec: IssuerSpec {
            ca: CaIssuer {
                secret_name: "zeabur-local-ca",
            },
        },
    })?;
    for operator in &prepared.operators {
        catalog::install(dev, operator)?;
    }
    test_s3(dev)?;
    zot(dev, &prepared.zot)?;
    builder(dev, &prepared.builder)
}

/// The test S3 the database backup test writes to, with its bucket.
fn test_s3(dev: &DevCluster) -> Result<(), String> {
    dev.kubectl()
        .arg("apply")
        .arg("-f")
        .arg(dev.root.join("web/e2e/manifests/s3.yaml"))
        .quiet()?;
    dev.rollout("s3-test", "deployment/seaweedfs", Duration::from_secs(180))?;
    wait_for("the test S3's bucket", Duration::from_secs(120), || {
        // weed shell answers on stderr, and can wait for the master for ever; `timeout` makes
        // that one failed try.
        let output = dev
            .kubectl()
            .args(["-n", "s3-test", "exec", "deploy/seaweedfs", "--", "sh", "-c"])
            .arg("echo s3.bucket.create -name backups | timeout 20 weed shell -master=localhost:9333 -filer=localhost:8888")
            .output()?;
        let said =
            String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
        if said.contains("created bucket") || said.contains("already exists") {
            Ok(())
        } else {
            Err(said.trim().to_owned())
        }
    })
    .inspect_err(|_| dev.diagnose("s3-test"))
}

/// zot, whose CA goes where the node's mirror reads it; containerd reads it on each pull.
fn zot(dev: &DevCluster, script: &catalog::Script) -> Result<(), String> {
    catalog::install(dev, script)?;
    dev.cmd("kubectl", INSTALL)
        .args([
            "-n",
            "zot",
            "wait",
            "certificate/zot-tls",
            "--for=condition=Ready",
        ])
        .arg("--timeout=120s")
        .quiet()
        .inspect_err(|_| {
            dev.diagnose("zot");
            dev.diagnose("cert-manager");
        })?;
    dev.rollout("zot", "statefulset/zot", Duration::from_secs(180))?;
    let ca = dev
        .kubectl()
        .args(["-n", "zot", "get", "secret", "zot-tls", "-o"])
        .arg(r#"go-template={{index .data "ca.crt" | base64decode}}"#)
        .read()?;
    dev.write("zot-ca.crt", &ca)?;
    dev.cmd("docker", QUICK)
        .args(["exec", "-i", cluster::NODE, "sh", "-c"])
        .arg(format!("cat >{ZOT_CA}.tmp && mv {ZOT_CA}.tmp {ZOT_CA}"))
        .input(ca)
        .quiet()
}

/// Zeabur Builder's images, built from source.
fn build_builder(dev: &DevCluster, builder_src: Option<&Path>) -> Result<Builder, String> {
    let src = if let Some(src) = builder_src {
        src.to_path_buf()
    } else {
        let dir = dev.state.join("builder");
        images::pinned_checkout(
            dev,
            &dir,
            "xtask/pins/zeabur-builder",
            "ZEABUR_BUILDER_GIT",
            "https://github.com/zeabur-oss/builder.git",
        )?;
        dir
    };
    let src = fs::canonicalize(&src)
        .map_err(|e| format!("Zeabur Builder's source {}: {e}", src.display()))?;
    dev.cmd("nix", BUILD)
        .arg("develop")
        .arg(&src)
        .args([
            "--command",
            "./scripts/build-images.sh",
            "zeabur-builder",
            "dev",
        ])
        .current_dir(&src)
        .run()
        .map_err(|e| format!("building Zeabur Builder: {e}"))?;
    let built: Vec<String> = BUILDER_IMAGES
        .iter()
        .map(|name| format!("zeabur-builder/{name}:dev"))
        .collect();
    let ids = built
        .iter()
        .map(|image| images::image_id(dev, image))
        .collect::<Result<Vec<_>, _>>()?;
    let tag = images::joint_tag(&ids);
    let mut tagged = Vec::new();
    for (image, name) in built.iter().zip(BUILDER_IMAGES) {
        let image_tag = format!("{REGISTRY_HOST}/zeabur-builder/{name}:{tag}");
        images::tag(dev, image, &image_tag)?;
        tagged.push(image_tag);
    }
    Ok(Builder {
        images: tagged,
        tag,
        chart: src.join("deploy/chart"),
    })
}

/// Zeabur Builder, installed from its chart.
fn builder(dev: &DevCluster, builder: &Builder) -> Result<(), String> {
    let Builder {
        images: built,
        tag,
        chart,
    } = builder;
    images::push(dev, built)?;
    // Helm installs the CRDs only on the first install.
    if dev
        .cmd("helm", QUICK)
        .args(["-n", "builder-system", "status", "builder"])
        .attempt()
    {
        dev.kubectl()
            .args(["apply", "--server-side", "-f"])
            .arg(chart.join("crds/crds.yaml"))
            .quiet()?;
    }
    // zot takes pushes only with a token that Builder signs with the key of zot-token-signer.
    // Builder follows zot-tls and gives its CA to buildkitd.
    let mut helm = dev
        .cmd("helm", INSTALL)
        .args(["upgrade", "--install", "builder"])
        .arg(chart)
        .args(["-n", "builder-system", "--create-namespace"]);
    for (value, image) in [
        ("image", "builder"),
        ("jobImage", "builder-job"),
        ("railpackImage", "builder-railpack"),
    ] {
        helm = helm
            .arg("--set")
            .arg(format!(
                "{value}.repository={REGISTRY_HOST}/zeabur-builder/{image}"
            ))
            .arg("--set")
            .arg(format!("{value}.tag={tag}"));
    }
    for value in [
        format!("registry.host={ZOT_HOST}"),
        "registry.tokenSecretRef.namespace=zot".to_owned(),
        "registry.tokenSecretRef.name=zot-token-signer".to_owned(),
        "registry.caSecretRef.namespace=zot".to_owned(),
        "registry.caSecretRef.name=zot-tls".to_owned(),
        "registry.inCluster.namespace=zot".to_owned(),
        r"registry.inCluster.podLabels.app\.kubernetes\.io/name=zot".to_owned(),
        // The Git server of scripts/e2e-git.sh.
        "allowedPrivateHosts={git.zeabur-e2e-git.svc.cluster.local:22}".to_owned(),
    ] {
        helm = helm.arg("--set").arg(value);
    }
    helm.quiet()
        .map_err(|e| format!("installing Zeabur Builder: {e}"))?;
    dev.rollout(
        "builder-system",
        "deployment/zeabur-builder",
        Duration::from_secs(180),
    )?;
    dev.platform("builder-system")
}

/// A cert-manager `ClusterIssuer` that signs with a CA.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClusterIssuer {
    api_version: &'static str,
    kind: &'static str,
    metadata: ObjectMeta,
    spec: IssuerSpec,
}

#[derive(Serialize)]
struct IssuerSpec {
    ca: CaIssuer,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CaIssuer {
    secret_name: &'static str,
}
