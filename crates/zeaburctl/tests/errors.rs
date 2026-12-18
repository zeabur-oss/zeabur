//! Errors of `zeaburctl` as a process: the JSON object on stderr and the exit code.

#[cfg(test)]
mod tests {
    use std::process::{Command, Output};

    use serde::Deserialize;

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Report {
        kind: String,
        detail: String,
        next: Vec<String>,
    }

    /// Runs zeaburctl without a terminal and with a kubeconfig that does not exist.
    fn run(args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_zeaburctl"))
            .args(args)
            .env("KUBECONFIG", "/nonexistent/kubeconfig")
            .env_remove("KUBERNETES_SERVICE_HOST")
            .output()
            .unwrap()
    }

    /// The error: the last line of stderr, after any progress.
    fn report(output: &Output) -> Report {
        assert!(output.stdout.is_empty(), "{output:?}");
        let stderr = String::from_utf8(output.stderr.clone()).unwrap();
        let last = stderr.lines().last().unwrap_or_default();
        serde_json::from_str(last).unwrap()
    }

    #[test]
    fn without_a_terminal_a_missing_service_exits_4_and_names_the_flag() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().to_str().unwrap();
        let output = run(&["up", folder, "--output", "json"]);
        assert_eq!(output.status.code(), Some(4));
        let report = report(&output);
        assert_eq!(report.kind, "needs_input");
        assert!(report.detail.contains("--service"), "{}", report.detail);
        assert_eq!(report.next, ["zeaburctl guide upload"]);
    }

    #[test]
    fn a_missing_argument_exits_4() {
        let output = run(&["templates", "export", "--output", "json"]);
        assert_eq!(output.status.code(), Some(4));
        let report = report(&output);
        assert_eq!(report.kind, "needs_input");
        assert!(report.detail.contains("--project"), "{}", report.detail);
        assert_eq!(report.next, ["zeaburctl guide"]);
    }

    #[test]
    fn an_unknown_topic_exits_2_and_lists_the_topics() {
        let output = run(&["guide", "nothing", "--output=json"]);
        assert_eq!(output.status.code(), Some(2));
        let report = report(&output);
        assert_eq!(report.kind, "invalid_command_line");
        assert!(report.detail.contains("upload"), "{}", report.detail);
    }

    #[test]
    fn an_unusable_kubeconfig_is_cannot_check_and_exits_3() {
        let output = run(&["doctor", "--output", "json"]);
        assert_eq!(output.status.code(), Some(3));
        let doctor = report(&output);
        assert_eq!(doctor.kind, "cannot_check");
        assert_eq!(doctor.next, ["zeaburctl guide check"]);

        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().to_str().unwrap();
        let output = run(&["up", folder, "--service", "site", "--output", "json"]);
        assert_eq!(output.status.code(), Some(3));
        assert_eq!(report(&output).kind, "cannot_check");
    }

    #[test]
    fn text_mode_keeps_one_error_line() {
        let output = run(&["doctor"]);
        assert_eq!(output.status.code(), Some(3));
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.starts_with("error: "), "{stderr}");
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
    }

    #[test]
    fn the_guide_prints_to_stdout_and_exits_0() {
        let output = run(&["guide"]);
        assert_eq!(output.status.code(), Some(0));
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.contains("zeaburctl guide <topic>"), "{stdout}");
    }
}
