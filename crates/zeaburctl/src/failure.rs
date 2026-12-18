//! How a failed command is reported: one line of text, or one JSON object, and an exit code.

use std::process::ExitCode;

use serde::Serialize;
use zeabur_core::problem::{self, Problem};

use crate::guide::Topic;
use crate::output::{self, Format};

/// What went wrong, for the `kind` field and the exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    /// The command ran and failed.
    Failed,
    /// A flag or value is wrong.
    InvalidCommandLine,
    /// The cluster or Zeabur Catalog cannot be reached.
    Unreachable,
    /// The target or the local state is reached, but the check cannot run: a kubeconfig that
    /// cannot be read or names no usable context, or a read that the cluster forbids.
    CannotCheck,
    /// A value or a decision is missing; the person has to give it.
    NeedsInput,
}

impl Kind {
    /// The process exit code.
    pub(crate) const fn exit_code(self) -> u8 {
        match self {
            Self::Failed | Self::InvalidCommandLine => 2,
            Self::Unreachable | Self::CannotCheck => 3,
            Self::NeedsInput => 4,
        }
    }
}

/// A failed command. As JSON on stderr it is `{"kind", "detail", "next"}`; `next` never holds a
/// secret, a token or a link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Failure {
    /// What went wrong.
    pub kind: Kind,
    /// The message for the person or the agent.
    pub detail: String,
    /// Commands to run next.
    pub next: Vec<String>,
}

impl Failure {
    pub(crate) fn new(kind: Kind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            next: Vec::new(),
        }
    }

    pub(crate) fn failed(detail: impl Into<String>) -> Self {
        Self::new(Kind::Failed, detail)
    }

    pub(crate) fn invalid_command_line(detail: impl Into<String>) -> Self {
        Self::new(Kind::InvalidCommandLine, detail)
    }

    pub(crate) fn unreachable(detail: impl Into<String>) -> Self {
        Self::new(Kind::Unreachable, detail)
    }

    pub(crate) fn cannot_check(detail: impl Into<String>) -> Self {
        Self::new(Kind::CannotCheck, detail)
    }

    pub(crate) fn needs_input(detail: impl Into<String>) -> Self {
        Self::new(Kind::NeedsInput, detail)
    }

    /// A problem of Zeabur's API: `unreachable` when the cluster cannot be reached or asks to
    /// slow down, `failed` otherwise.
    pub(crate) fn from_problem(problem: &Problem) -> Self {
        let kind = if matches!(
            problem.kind,
            problem::Kind::Unavailable | problem::Kind::TooManyRequests
        ) {
            Kind::Unreachable
        } else {
            Kind::Failed
        };
        let detail = if problem.detail.is_empty() {
            "Zeabur gave no reason.".to_owned()
        } else {
            problem.detail.clone()
        };
        Self::new(kind, detail)
    }

    /// Adds a command to run next.
    pub(crate) fn with_next(mut self, command: impl Into<String>) -> Self {
        self.next.push(command.into());
        self
    }

    /// Adds the guide topic that explains the command that failed.
    pub(crate) fn with_guide(self, topic: Topic) -> Self {
        self.with_next(format!("zeaburctl guide {}", topic.name()))
    }

    /// Writes the failure to stderr in `format`.
    pub(crate) fn report(&self, format: Format) -> ExitCode {
        match format {
            Format::Text => output::error(&self.detail),
            Format::Json => match serde_json::to_string(self) {
                Ok(json) => output::info(&json),
                Err(error) => output::error(&error.to_string()),
            },
        }
        ExitCode::from(self.kind.exit_code())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_follow_the_shared_table() {
        assert_eq!(Kind::Failed.exit_code(), 2);
        assert_eq!(Kind::InvalidCommandLine.exit_code(), 2);
        assert_eq!(Kind::Unreachable.exit_code(), 3);
        assert_eq!(Kind::CannotCheck.exit_code(), 3);
        assert_eq!(Kind::NeedsInput.exit_code(), 4);
    }

    #[test]
    fn a_failure_is_one_object_with_kind_detail_and_next() {
        let failure =
            Failure::needs_input("Name the service with --service.").with_guide(Topic::Upload);
        assert_eq!(
            serde_json::to_string(&failure).unwrap(),
            r#"{"kind":"needs_input","detail":"Name the service with --service.","next":["zeaburctl guide upload"]}"#
        );
    }

    #[test]
    fn an_unavailable_cluster_is_unreachable_and_a_refusal_failed() {
        let down = Problem::new(problem::Kind::Unavailable, "cannot reach");
        assert_eq!(Failure::from_problem(&down).kind, Kind::Unreachable);
        let refused = Problem::new(problem::Kind::Forbidden, "You cannot.");
        let failure = Failure::from_problem(&refused);
        assert_eq!(failure.kind, Kind::Failed);
        assert_eq!(failure.detail, "You cannot.");
    }
}
