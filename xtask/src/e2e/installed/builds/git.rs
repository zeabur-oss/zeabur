//! Deploying from Git with `kubectl` only, as `docs/deploy/kubectl.mdx` teaches.

use std::fs;
use std::time::Duration;

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::e2e::installed::{ApiToken, Forward, Project};
use crate::process::{Cmd, QUICK, wait_for};

const SERVICE: &str = "git-push";

/// The token pushes a commit to the branch a `Build` follows, finds the `BuildRun` of that commit,
/// and the service serves it. Then a broken commit: its run names the failed step and has the log,
/// while the service still serves the release before. So the rollout and the URL alone would not
/// tell that the build failed.
#[test]
#[ignore = "needs an installed Zeabur with Zeabur Builder (cargo xtask e2e --profile full)"]
fn an_api_token_deploys_from_git_with_kubectl() {
    let server = GitServer::new();
    let project = Project::new("token-git");
    let token = ApiToken::new(&project);

    let first = server.push(&serving("revision one"), "Serve revision one");
    token
        .kubectl()
        .args(["apply", "-f", "-"])
        .input(service(&project, &server).to_string())
        .quiet()
        .unwrap();
    let built = run_of(&token, &first);
    assert_eq!(built["status"]["phase"], "Succeeded", "{built}");
    let image = format!(
        "{}:{}",
        built["status"]["image"].as_str().unwrap(),
        built["status"]["tags"][0].as_str().unwrap()
    );
    let path = format!(r#"{{.spec.template.spec.containers[?(@.name=="{SERVICE}")].image}}"#);
    wait(
        &token,
        &format!("deployment/{SERVICE}"),
        &format!("{path}={image}"),
        Duration::from_mins(5),
    );
    token.rolled_out(SERVICE, Duration::from_mins(10));
    wait_for("revision one", Duration::from_secs(30), || {
        served().and_then(|page| match page.trim() {
            "revision one" => Ok(()),
            _ => Err(page),
        })
    })
    .unwrap();

    let broken = server.push(
        "FROM docker.io/library/busybox:1.37\nRUN echo broken-build && exit 1\n",
        "Break the build",
    );
    let failed = run_of(&token, &broken);
    assert_eq!(failed["status"]["phase"], "Failed", "{failed}");
    let step = failed["status"]["failedStep"]["name"].as_str().unwrap();
    assert!(step.contains("RUN echo broken-build"), "{step}");
    let log = token
        .kubectl()
        .args(["logs", "--all-containers", "--tail=-1", "--selector"])
        .arg(format!(
            "builder.zeabur.com/buildrun={}",
            failed["metadata"]["name"].as_str().unwrap()
        ))
        .read()
        .unwrap();
    assert!(log.contains("broken-build"), "{log}");

    let running = token
        .kubectl()
        .args(["get", "deployment", SERVICE, "-o"])
        .arg(format!("jsonpath={path}"))
        .read()
        .unwrap();
    assert_eq!(running, image);
    token.rolled_out(SERVICE, Duration::from_secs(10));
    assert_eq!(served().unwrap().trim(), "revision one");
}

/// A Dockerfile whose site is `text`.
fn serving(text: &str) -> String {
    format!(
        r#"FROM docker.io/library/busybox:1.37
RUN mkdir /www && echo '{text}' >/www/index.html
USER 65534
EXPOSE 8080
CMD ["httpd", "-f", "-p", "8080", "-h", "/www"]
"#
    )
}

/// The service's page. The development cluster's Traefik has no certificate for the domain.
fn served() -> Result<String, String> {
    Cmd::new("curl", QUICK)
        .args(["-fsSk", "--max-time", "10"])
        .arg(format!("https://{SERVICE}.localhost/"))
        .probe()
}

fn wait(token: &ApiToken<'_>, object: &str, condition: &str, timeout: Duration) {
    token
        .cmd("kubectl", timeout + QUICK)
        .args(["wait", object])
        .arg(format!("--for=jsonpath={condition}"))
        .arg(format!("--timeout={}s", timeout.as_secs()))
        .quiet()
        .inspect_err(|_| token.project.dev.diagnose(&token.project.name))
        .unwrap();
}

/// The `BuildRun` of `commit`, once it has ended.
fn run_of(token: &ApiToken<'_>, commit: &str) -> Value {
    let get = |object: &str| -> Value {
        let object = token
            .kubectl()
            .args(["get", object, "-o", "json"])
            .read()
            .unwrap();
        serde_json::from_str(&object).unwrap()
    };
    wait(
        token,
        &format!("build/{SERVICE}"),
        &format!("{{.status.lastRunRevision}}={commit}"),
        Duration::from_mins(5),
    );
    let build = get(&format!("build/{SERVICE}"));
    let run = format!(
        "buildrun/{}",
        build["status"]["lastBuildRunRef"].as_str().unwrap()
    );
    wait(
        token,
        &run,
        "{.status.completionTime}",
        Duration::from_mins(15),
    );
    let run = get(&run);
    assert_eq!(run["spec"]["revision"], commit, "{run}");
    run
}

/// What Zeabur makes of a service from Git (`crates/zeabur-plan/src/built_service.rs`): a deploy
/// key, a `Build` that tells Keel of each image, and a Deployment Keel moves to it.
fn service(project: &Project, server: &GitServer) -> Value {
    let labels = json!({"zeabur.com/service": SERVICE});
    let metadata = json!({"name": SERVICE, "labels": labels});
    let repository = format!("zot.zot.svc:5000/{}/{SERVICE}", project.name);
    let credentials = format!("{SERVICE}-git");
    json!({"apiVersion": "v1", "kind": "List", "items": [
        {
            "apiVersion": "v1", "kind": "Secret", "type": "kubernetes.io/ssh-auth",
            "metadata": {"name": credentials, "labels": {
                "builder.zeabur.com/git-credentials": "true", "zeabur.com/service": SERVICE,
            }},
            "stringData": {
                "ssh-privatekey": server.file("key"),
                "known_hosts": format!("{} {}", server.host(), server.host_key()),
            },
        },
        {
            "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build", "metadata": metadata,
            "spec": {
                "builderRef": "dockerfile",
                "source": {"type": "git", "git": {
                    "url": format!("ssh://git@{}/srv/site.git", server.host()),
                    "ref": "main", "credentialsRef": {"name": credentials},
                }},
                "output": {"image": repository},
                "triggers": {"pollInterval": "10s"},
                "notify": [{
                    "type": "keel",
                    "url": "http://keel.keel.svc.cluster.local:9300/v1/webhooks/native",
                }],
            },
        },
        {
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {
                "name": SERVICE, "labels": labels, "annotations": {"keel.sh/policy": "force"},
            },
            "spec": {"selector": {"matchLabels": labels}, "template": {
                "metadata": {"labels": labels},
                "spec": {"containers": [{
                    "name": SERVICE, "image": format!("{repository}:pending"),
                    "ports": [{"containerPort": 8080}],
                    "readinessProbe": {
                        "httpGet": {"path": "/", "port": 8080}, "periodSeconds": 2,
                    },
                }]},
            }},
        },
        {
            "apiVersion": "v1", "kind": "Service", "metadata": metadata,
            "spec": {"selector": labels, "ports": [{"port": 80, "targetPort": 8080}]},
        },
        {
            "apiVersion": "networking.k8s.io/v1", "kind": "Ingress", "metadata": metadata,
            "spec": {"rules": [{"host": format!("{SERVICE}.localhost"), "http": {"paths": [{
                "path": "/", "pathType": "Prefix",
                "backend": {"service": {"name": SERVICE, "port": {"number": 80}}},
            }]}}]},
        },
    ]})
}

/// Git over SSH in the cluster, with one repository, `/srv/site.git`, and one deploy key.
#[derive(Debug)]
struct GitServer {
    /// The keys and the checkout, `site`.
    work: TempDir,
    forward: Forward,
    project: Project,
}

const SSHD: &str = "\
apk add --no-cache git openssh-server >/dev/null
adduser -D -s /bin/sh git
sed -i 's/^git:!/git:*/' /etc/shadow
install -d -o git -g git -m 700 /home/git/.ssh
install -o git -g git -m 600 /keys/authorized_keys /home/git/.ssh/authorized_keys
install -m 600 /keys/host /etc/ssh/ssh_host_ed25519_key
git init -q --bare -b main /srv/site.git
chown -R git:git /srv/site.git
exec /usr/sbin/sshd -D -e -o HostKey=/etc/ssh/ssh_host_ed25519_key -o PasswordAuthentication=no
";

impl GitServer {
    fn new() -> Self {
        let work = TempDir::new().unwrap();
        for key in ["host", "key"] {
            Cmd::new("ssh-keygen", QUICK)
                .args(["-q", "-t", "ed25519", "-N", "", "-C", key, "-f"])
                .arg(work.path().join(key))
                .quiet()
                .unwrap();
        }
        let project = Project::new("git-server");
        let read = |name: &str| fs::read_to_string(work.path().join(name)).unwrap();
        let labels = json!({"app": "git"});
        let metadata = json!({"name": "git", "namespace": project.name});
        for object in [
            json!({
                "apiVersion": "v1", "kind": "Secret", "metadata": metadata,
                "stringData": {"host": read("host"), "authorized_keys": read("key.pub")},
            }),
            json!({
                "apiVersion": "apps/v1", "kind": "Deployment", "metadata": metadata,
                "spec": {"selector": {"matchLabels": labels}, "template": {
                    "metadata": {"labels": labels},
                    "spec": {
                        "containers": [{
                            "name": "git", "image": "docker.io/library/alpine:3.22",
                            "command": ["sh", "-ec", SSHD],
                            "ports": [{"containerPort": 22}],
                            "readinessProbe": {"tcpSocket": {"port": 22}, "periodSeconds": 2},
                            "volumeMounts": [{"name": "keys", "mountPath": "/keys"}],
                        }],
                        "volumes": [{"name": "keys", "secret": {"secretName": "git"}}],
                    },
                }},
            }),
            json!({
                "apiVersion": "v1", "kind": "Service", "metadata": metadata,
                "spec": {"selector": labels, "ports": [{"port": 22}]},
            }),
        ] {
            project.dev.apply_object(&object).unwrap();
        }
        let timeout = Duration::from_mins(5);
        project
            .dev
            .cmd("kubectl", timeout + QUICK)
            .args(["-n", &project.name, "rollout", "status", "deployment/git"])
            .arg(format!("--timeout={}s", timeout.as_secs()))
            .run()
            .inspect_err(|_| project.dev.diagnose(&project.name))
            .unwrap();
        let forward = Forward::new(&project.dev.kubeconfig(), &project, "svc/git", 22);
        let server = Self {
            work,
            forward,
            project,
        };
        fs::write(
            server.work.path().join("known_hosts"),
            format!(
                "[127.0.0.1]:{} {}\n",
                server.forward.port,
                server.host_key()
            ),
        )
        .unwrap();
        let site = server.work.path().join("site");
        fs::create_dir(site).unwrap();
        server.git(&["init", "-q", "-b", "main"]);
        server
    }

    /// Its name in the cluster.
    fn host(&self) -> String {
        format!("git.{}.svc.cluster.local", self.project.name)
    }

    fn file(&self, name: &str) -> String {
        fs::read_to_string(self.work.path().join(name)).unwrap()
    }

    /// Its public key as `known_hosts` has it, without the comment.
    fn host_key(&self) -> String {
        let key = self.file("host.pub");
        let (key, _comment) = key.trim().rsplit_once(' ').unwrap();
        key.to_owned()
    }

    fn git(&self, args: &[&str]) -> String {
        let work = self.work.path().display();
        Cmd::new("git", QUICK)
            .args(args)
            .current_dir(self.work.path().join("site"))
            .env(
                "GIT_SSH_COMMAND",
                format!(
                    "ssh -i {work}/key -o IdentitiesOnly=yes -o UserKnownHostsFile={work}/known_hosts"
                ),
            )
            .read()
            .unwrap()
    }

    /// Commits `dockerfile` and pushes it to `main`; the commit.
    fn push(&self, dockerfile: &str, message: &str) -> String {
        fs::write(self.work.path().join("site/Dockerfile"), dockerfile).unwrap();
        self.git(&["add", "-A"]);
        self.git(&[
            "-c",
            "user.name=e2e",
            "-c",
            "user.email=e2e@zeabur.localhost",
            "commit",
            "-q",
            "-m",
            message,
        ]);
        let remote = format!("ssh://git@127.0.0.1:{}/srv/site.git", self.forward.port);
        self.git(&["push", "-q", &remote, "main"]);
        self.git(&["rev-parse", "HEAD"]).trim().to_owned()
    }
}
