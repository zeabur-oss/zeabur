//! `cargo xtask dev-cluster` with stand-ins for the tools it runs.

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;
    use std::process::{Command, Output, Stdio};
    use std::time::{Duration, Instant};
    use std::{fs, thread};

    /// `xtask dev-cluster <args>`, with each shell script of `tools` in `dir` as the tool it names.
    fn command(dir: &Path, args: &[&str], tools: &[(&str, &str)]) -> Command {
        for (name, script) in tools {
            let tool = dir.join(name);
            fs::write(&tool, format!("#!/bin/sh\n{script}\n")).unwrap();
            fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = std::env::var("PATH").unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
        command
            .arg("dev-cluster")
            .args(args)
            .env("PATH", format!("{}:{path}", dir.display()));
        command
    }

    fn dev_cluster(args: &[&str], tools: &[(&str, &str)]) -> Output {
        let dir = tempfile::tempdir().unwrap();
        command(dir.path(), args, tools).output().unwrap()
    }

    /// Asks `check` until it has an answer, for at most 20 seconds.
    fn wait_for<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(answer) = check() {
                return answer;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn down_fails_when_the_cluster_is_not_deleted() {
        let output = dev_cluster(&["down"], &[("k3d", "echo 'no Docker' >&2; exit 1")]);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{errors}");
        assert!(errors.contains("no Docker"), "{errors}");
    }

    #[test]
    fn a_snapshot_fails_when_a_kind_cannot_be_listed() {
        let kubectl = r#"case "$*" in
            *api-resources*) echo storageclasses.storage.k8s.io ;;
            *"get namespaces"*) echo '{"items": []}' ;;
            *) echo 'connection refused' >&2; exit 1 ;;
            esac"#;
        let output = dev_cluster(&["snapshot"], &[("kubectl", kubectl)]);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{errors}");
        assert!(errors.contains("storageclasses.storage.k8s.io"), "{errors}");
    }

    #[test]
    fn up_installs_the_identity_that_the_given_chart_names() {
        let chart = tempfile::tempdir().unwrap();
        fs::write(
            chart.path().join("Chart.yaml"),
            "apiVersion: v2\nname: zeabur\nversion: 9.0.0\ndependencies:\n  \
             - name: identity\n    version: 9.9.9\n    repository: oci://example.test/charts\n",
        )
        .unwrap();
        let output = dev_cluster(
            &["up", "--zeabur-chart", chart.path().to_str().unwrap()],
            &[
                ("k3d", "exit 1"),
                // `docker build -` reads its input, or the writer can get a broken pipe.
                (
                    "docker",
                    "case $1 in build) cat >/dev/null ;; esac; echo aarch64",
                ),
                ("curl", "printf 404"),
            ],
        );
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{errors}");
        assert!(errors.contains("Zeabur Identity v9.9.9"), "{errors}");
    }

    #[test]
    fn a_terminated_run_ends_the_command_under_way() {
        assert_terminated_run_ends("");
    }

    #[test]
    fn a_terminated_run_ends_a_command_that_ignores_the_signal() {
        assert_terminated_run_ends("trap '' TERM");
    }

    /// Sends TERM to a run whose tool runs `setup` first, and expects that the tool's child ends.
    fn assert_terminated_run_ends(setup: &str) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pid");
        let k3d = format!("{setup}\nsleep 60 &\necho $! >'{}'\nwait", file.display());
        let mut run = command(dir.path(), &["down"], &[("k3d", &k3d)])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let sleep = wait_for("k3d to start", || {
            fs::read_to_string(&file)
                .ok()
                .filter(|pid| pid.ends_with('\n'))
        });
        let kill = |args: &[&str]| {
            Command::new("kill")
                .args(args)
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success()
        };
        assert!(kill(&["-TERM", &run.id().to_string()]));
        assert_eq!(run.wait().unwrap().code(), Some(143));
        wait_for("what k3d started to end", || {
            (!kill(&["-0", sleep.trim()])).then_some(())
        });
    }
}
