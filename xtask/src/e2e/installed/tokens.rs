//! An API token does what the docs show automation do, in its project and nowhere else.

use std::io::{BufRead as _, BufReader};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::Duration;

use super::{ApiToken, Project, TOKENS};
use crate::e2e::WHOAMI;
use crate::process::{Cmd, QUICK, wait_for};

#[test]
#[ignore = "needs an installed Zeabur (cargo xtask e2e)"]
fn an_api_token_does_a_developers_work_in_its_project() {
    let project = Project::new("token-work");
    let token = ApiToken::new(&project);
    let kubectl = |args: &[&str]| token.kubectl().args(args).read().unwrap();

    let user = kubectl(&[
        "auth",
        "whoami",
        "-o",
        "jsonpath={.status.userInfo.username}",
    ]);
    assert_eq!(
        user,
        format!("system:serviceaccount:{TOKENS}:{}", token.name)
    );

    kubectl(&[
        "create",
        "deployment",
        "probe",
        "--image=busybox:1.37",
        "--replicas=0",
    ]);
    kubectl(&["set", "image", "deployment/probe", "busybox=busybox:1.36"]);
    kubectl(&[
        "create",
        "secret",
        "generic",
        "probe",
        "--from-literal=LOG_LEVEL=info",
    ]);
    kubectl(&[
        "patch",
        "secret",
        "probe",
        "--type=merge",
        "-p",
        r#"{"stringData": {"LOG_LEVEL": "debug"}}"#,
    ]);
    kubectl(&["set", "env", "deployment/probe", "--from=secret/probe"]);

    let talk = "echo started; exec sleep infinity";
    kubectl(&[
        "create",
        "deployment",
        "talker",
        "--image=busybox:1.37",
        "--",
        "sh",
        "-c",
        talk,
    ]);
    token.rolled_out("talker", Duration::from_mins(3));
    wait_for("the talker's log", Duration::from_secs(30), || match token
        .kubectl()
        .args(["logs", "deployment/talker"])
        .probe()?
    {
        log if log == "started\n" => Ok(()),
        log => Err(format!("{log:?}")),
    })
    .unwrap();
    kubectl(&["exec", "deployment/talker", "--", "true"]);
    kubectl(&["rollout", "restart", "deployment/talker"]);
    token.rolled_out("talker", Duration::from_mins(3));
}

#[test]
#[ignore = "needs an installed Zeabur (cargo xtask e2e)"]
fn an_api_token_is_refused_outside_its_project() {
    let project = Project::new("token-refused");
    let token = ApiToken::new(&project);
    for args in [
        "create namespace zeabur-e2e-token-probe",
        "-n zeabur-e2e-second get deployments",
        "label nodes --all zeabur.com/token-probe=1",
        "-n zeabur-api-tokens get serviceaccounts",
        &format!("-n zeabur-api-tokens create token {}", token.name),
        "-n zeabur-api-tokens run token-probe --image=busybox:1.37",
    ] {
        let refusal = token
            .kubectl()
            .args(args.split(' '))
            .probe()
            .expect_err(args);
        assert!(refusal.to_lowercase().contains("forbidden"), "{refusal}");
    }
}

/// The port-forward a database page shows (`web/src/model/databases.ts`, `outside`).
#[test]
#[ignore = "needs an installed Zeabur (cargo xtask e2e)"]
fn an_api_token_forwards_a_port_to_its_service() {
    let project = Project::new("token-port");
    let token = ApiToken::new(&project);
    let image = format!("--image={WHOAMI}");
    for args in [
        ["create", "deployment", "web", &image, "--port=80"].as_slice(),
        &["expose", "deployment", "web", "--port=80"],
    ] {
        token.kubectl().args(args).quiet().unwrap();
    }
    token.rolled_out("web", Duration::from_mins(3));

    let forward = Forward::new(&token, "svc/web");
    let answer = Cmd::new("curl", QUICK)
        .args(["-fsS", "--max-time", "10"])
        .arg(format!("http://127.0.0.1:{}/", forward.port))
        .probe()
        .unwrap();
    assert!(answer.starts_with("Hostname: web-"), "{answer}");
}

/// `kubectl port-forward` from a free port of this machine to port 80 of `target`.
#[derive(Debug)]
struct Forward {
    kubectl: Child,
    /// It prints a line for each connection, and a closed pipe would end it.
    _output: BufReader<ChildStdout>,
    port: u16,
}

impl Forward {
    fn new(token: &ApiToken<'_>, target: &str) -> Self {
        let mut kubectl = Command::new("kubectl")
            .args(["port-forward", target, ":80"])
            .env("KUBECONFIG", token.kubeconfig.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        // `Forwarding from 127.0.0.1:41233 -> 80`, once it listens.
        let mut output = BufReader::new(kubectl.stdout.take().unwrap());
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        let port = line
            .strip_prefix("Forwarding from 127.0.0.1:")
            .and_then(|rest| rest.split(' ').next()?.parse().ok());
        let mut forward = Self {
            kubectl,
            _output: output,
            port: 0,
        };
        forward.port = port.expect(&line);
        forward
    }
}

impl Drop for Forward {
    fn drop(&mut self) {
        self.kubectl.kill().unwrap();
        self.kubectl.wait().unwrap();
    }
}
