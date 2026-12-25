//! Deploying from source with an API token. These need Zeabur Builder (the full profile).

use std::fs;
use std::time::Duration;

use super::{ApiToken, Project};
use crate::process::{BUILD, QUICK};

/// `zeaburctl` with the token's kubeconfig only (`docs/deploy/from-outside.mdx`). It doesn't name
/// the project: the context's namespace is the default.
#[test]
#[ignore = "needs an installed Zeabur with Zeabur Builder (cargo xtask e2e --profile full)"]
fn an_api_token_deploys_a_folder_with_zeaburctl() {
    let project = Project::new("token-up");
    let token = ApiToken::new(&project);
    // As saving the token's access makes it (crates/zeabur-api/src/members/access.rs).
    token.bind(Some("zot"), "zeabur-registry-client");

    let site = tempfile::tempdir().unwrap();
    fs::write(
        site.path().join("Dockerfile"),
        "FROM docker.io/traefik/whoami:v1.10\n",
    )
    .unwrap();
    token
        .cmd(project.dev.root.join("target/debug/zeaburctl"), BUILD)
        .arg("up")
        .arg(site.path())
        .args(["--service", "web", "--port", "80"])
        .args(["--method", "dockerfile", "--yes"])
        .run()
        .unwrap();
    token
        .kubectl()
        .args(["wait", "--for=create", "deployment/web", "--timeout=60s"])
        .quiet()
        .unwrap();
    token.rolled_out("web", Duration::from_mins(15));

    // Building again.
    token
        .kubectl()
        .args(["annotate", "builds.builder.zeabur.com/web"])
        .arg("builder.zeabur.com/rebuild=2026-01-01T00:00:00Z")
        .quiet()
        .unwrap();
}

/// As `docs/deploy/kubectl.mdx` teaches.
#[test]
#[ignore = "needs an installed Zeabur with Zeabur Builder (cargo xtask e2e --profile full)"]
fn an_api_token_deploys_from_git_with_kubectl() {
    let project = Project::new("token-git");
    let token = ApiToken::new(&project);
    project
        .dev
        .cmd(project.dev.root.join("scripts/e2e-git.sh"), BUILD + QUICK)
        .arg(&project.name)
        .arg(token.kubeconfig.path())
        .run()
        .unwrap();
}
