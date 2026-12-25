//! `cargo xtask dev-cluster` with stand-ins for `k3d` and `kubectl` that fail.

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::{Command, Output};

    /// Runs `xtask dev-cluster <command>`, with the shell script `script` as the tool `name`.
    fn dev_cluster(command: &str, name: &str, script: &str) -> Output {
        let tools = tempfile::tempdir().unwrap();
        let tool = tools.path().join(name);
        fs::write(&tool, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
        let path = std::env::var("PATH").unwrap();
        Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args(["dev-cluster", command])
            .env("PATH", format!("{}:{path}", tools.path().display()))
            .output()
            .unwrap()
    }

    #[test]
    fn down_fails_when_the_cluster_is_not_deleted() {
        let output = dev_cluster("down", "k3d", "echo 'no Docker' >&2; exit 1");
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{errors}");
        assert!(errors.contains("no Docker"), "{errors}");
    }

    #[test]
    fn a_snapshot_fails_when_a_kind_cannot_be_listed() {
        let output = dev_cluster(
            "snapshot",
            "kubectl",
            r#"case "$*" in
            *api-resources*) echo storageclasses.storage.k8s.io ;;
            *"get namespaces"*) echo '{"items": []}' ;;
            *) echo 'connection refused' >&2; exit 1 ;;
            esac"#,
        );
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{errors}");
        assert!(errors.contains("storageclasses.storage.k8s.io"), "{errors}");
    }
}
