//! What a container runs in place of its image's own command.
//!
//! Before a container starts, the kubelet expands each word of `command` and `args`
//! [k8s-expand]. It reads a word from left to right:
//!
//! - `$$` becomes `$`;
//! - `$(NAME)`, up to the first `)`, becomes the value of the variable, or stays when the container
//!   has no such variable;
//! - `$` with any other character stays, together with that character.
//!
//! A shell line has `$` of its own, so [`StartCommand::Shell`] holds the line that the shell gets
//! and only its stored form is escaped.
//!
//! [k8s-expand]: https://github.com/kubernetes/kubernetes/blob/v1.37.4/third_party/forked/golang/expansion/expand.go

use k8s_openapi::api::core::v1::{EnvFromSource, EnvVar};
use serde::{Deserialize, Serialize};

const SHELL: [&str; 2] = ["/bin/sh", "-c"];

/// What a container runs in place of its image's own command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum StartCommand {
    /// One line, or a script, that `/bin/sh -c` runs.
    Shell {
        /// The line as the shell gets it. Kubernetes replaces nothing in it.
        line: String,
    },
    /// A program and its arguments. No shell reads them.
    Program {
        /// The container's `command`, as Kubernetes holds it. Kubernetes replaces `$(NAME)` with
        /// the variable's value. Empty: the image's own start program.
        #[serde(default)]
        command: Vec<String>,
        /// The container's `args`, as Kubernetes holds them. Kubernetes replaces `$(NAME)` with
        /// the variable's value.
        #[serde(default)]
        args: Vec<String>,
    },
}

impl StartCommand {
    /// What a container with this `command` and `args` runs. `None`: its image's own command.
    ///
    /// It is a shell line only when Zeabur writes that line back to a container that runs the
    /// same. So a line in which Kubernetes puts, or can put, a variable's value is a program.
    /// `env` and `env_from` are the container's.
    #[must_use]
    pub fn of(
        command: &[String],
        args: &[String],
        env: &[EnvVar],
        env_from: &[EnvFromSource],
    ) -> Option<Self> {
        if command.is_empty() && args.is_empty() {
            return None;
        }
        if let ([shell, flag, stored], []) = (command, args)
            && [shell, flag] == SHELL
            && let Some(line) = unescaped(stored, |name| unset(name, env, env_from))
            && !line.trim().is_empty()
        {
            return Some(Self::Shell { line });
        }
        Some(Self::Program {
            command: command.to_vec(),
            args: args.to_vec(),
        })
    }

    /// Whether it names nothing to run.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Shell { line } => line.trim().is_empty(),
            Self::Program { command, args } => command.is_empty() && args.is_empty(),
        }
    }

    /// The container's `command` and `args`; `None` for one that it does not set.
    #[must_use]
    pub fn fields(&self) -> (Option<Vec<String>>, Option<Vec<String>>) {
        let set = |words: &Vec<String>| (!words.is_empty()).then(|| words.clone());
        match self {
            Self::Shell { line } => {
                let words = SHELL.map(str::to_owned).into_iter().chain([escaped(line)]);
                (Some(words.collect()), None)
            }
            Self::Program { command, args } => (set(command), set(args)),
        }
    }
}

/// `line` so that the kubelet's expansion gives `line` again: a `$` before another `$` or a `(` is
/// doubled, whatever the name in the parentheses.
fn escaped(line: &str) -> String {
    let mut stored = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        stored.push(c);
        if c == '$' && matches!(chars.peek(), Some('$' | '(')) {
            stored.push('$');
        }
    }
    stored
}

/// What the kubelet makes of `stored`; `None` when that depends on a variable that is not `unset`.
fn unescaped(stored: &str, unset: impl Fn(&str) -> bool) -> Option<String> {
    let mut line = String::with_capacity(stored.len());
    let mut rest = stored;
    while let Some((text, after)) = rest.split_once('$') {
        line.push_str(text);
        line.push('$');
        rest = after;
        if let Some(next) = after.strip_prefix('$') {
            rest = next;
        } else if let Some((name, next)) = after.strip_prefix('(').and_then(|r| r.split_once(')')) {
            if !unset(name) {
                return None;
            }
            line.extend(["(", name, ")"]);
            rest = next;
        }
    }
    line.push_str(rest);
    Some(line)
}

/// Whether the container has no variable `name`, as `date +%F` in `$(date +%F)`.
///
/// The kubelet adds variables for the namespace's Services. It writes their names in upper case
/// [k8s-envvars], so a name with any other letter or sign is none of them. A key of a `ConfigMap`
/// or a `Secret` has letters, digits, `-`, `_` and `.` only [k8s-keys].
///
/// [k8s-envvars]: https://github.com/kubernetes/kubernetes/blob/v1.37.4/pkg/kubelet/envvars/envvars.go
/// [k8s-keys]: https://github.com/kubernetes/kubernetes/blob/v1.37.4/staging/src/k8s.io/apimachinery/pkg/util/validation/validation.go
fn unset(name: &str, env: &[EnvVar], env_from: &[EnvFromSource]) -> bool {
    let of_service = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    let from_key = |source: &EnvFromSource| {
        name.strip_prefix(source.prefix.as_deref().unwrap_or_default())
            .is_some_and(is_key)
    };
    !of_service
        && env.iter().all(|variable| variable.name != name)
        && !env_from.iter().any(from_key)
}

fn is_key(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Expand` of Kubernetes v1.37.4 with a few variables, character by character as it is
    /// written there.
    fn expand(input: &str) -> String {
        let chars: Vec<char> = input.chars().collect();
        let mut out = String::new();
        let mut at = 0;
        while at < chars.len() {
            if chars[at] != '$' || at + 1 == chars.len() {
                out.push(chars[at]);
                at += 1;
                continue;
            }
            match chars[at + 1] {
                '$' => {
                    out.push('$');
                    at += 2;
                }
                '(' => {
                    if let Some(length) = chars[at + 2..].iter().position(|c| *c == ')') {
                        let name: String = chars[at + 2..at + 2 + length].iter().collect();
                        match name.as_str() {
                            "PORT" => out.push_str("8080"),
                            "HOME" => out.push_str("/root"),
                            "foo-bar" | "foo.bar" | "date +%F" => out.push_str("a value"),
                            _ => out.extend(["$(", &name, ")"]),
                        }
                        at += length + 3;
                    } else {
                        out.push_str("$(");
                        at += 2;
                    }
                }
                other => {
                    out.extend(['$', other]);
                    at += 2;
                }
            }
        }
        out
    }

    /// A container's `command` and `args`; no words for one that is not set.
    type Lists = [Vec<String>; 2];

    fn lists(command: &[&str], args: &[&str]) -> Lists {
        [command, args].map(|words| words.iter().map(|w| (*w).to_owned()).collect())
    }

    /// The words the process gets.
    fn process(lists: &Lists) -> Lists {
        lists
            .each_ref()
            .map(|words| words.iter().map(|word| expand(word)).collect())
    }

    fn read([command, args]: &Lists) -> Option<StartCommand> {
        StartCommand::of(command, args, &[], &[])
    }

    fn written(command: &StartCommand) -> Lists {
        <[_; 2]>::from(command.fields()).map(Option::unwrap_or_default)
    }

    const LINES: &[&str] = &[
        "npm run migrate && npm start",
        "echo $HOME",
        r#"echo "it's" '$PORT'"#,
        "set -e\n\nexec node server.js\n",
        "echo 'a  b' \\\n  c",
        "echo ${PORT:-80} $1 $",
        "echo $é",
    ];

    #[test]
    fn the_shell_gets_the_line_a_person_typed() {
        let more = [
            "echo $(PORT)",
            "echo $(date)",
            "echo $(foo-bar) $(foo.bar)",
            "echo $(date +%F) $(hostname -s)",
            "echo $(echo $(PORT))",
            "echo $(echo $$)",
            "echo $(PORT",
            "echo $()",
            "kill $$",
            "echo $$$(PORT) $$$$",
        ];
        for line in LINES.iter().chain(&more) {
            let typed = StartCommand::Shell {
                line: (*line).to_owned(),
            };
            let stored = written(&typed);
            assert_eq!(process(&stored)[0], ["/bin/sh", "-c", line], "{line:?}");
            assert_eq!(read(&stored), Some(typed), "{line:?}");
        }
    }

    #[test]
    fn a_command_read_and_written_keeps_its_lists() {
        for line in LINES {
            let stored = lists(&["/bin/sh", "-c", line], &[]);
            let command = read(&stored).unwrap();
            assert!(matches!(command, StartCommand::Shell { .. }), "{line:?}");
            assert_eq!(written(&command), stored);
        }
        let programs: [(&[&str], &[&str]); 7] = [
            (&["node", "server.js"], &[]),
            (&[], &["--port=$(PORT)", "", "a b", "it's", "$HOME"]),
            (&["/bin/sh", "-c"], &["echo $(date +%F) $$"]),
            (&["/bin/sh", "-c", "echo $1"], &["sh", "a\nb"]),
            (&["/bin/sh", "-c", "listen $(PORT)"], &[]),
            (&["/bin/sh", "-c", ""], &[]),
            (&["sh", "-c", "exec node ."], &[]),
        ];
        for (command, args) in programs {
            let stored = lists(command, args);
            let command = read(&stored).unwrap();
            assert!(
                matches!(command, StartCommand::Program { .. }),
                "{stored:?}"
            );
            assert_eq!(written(&command), stored);
        }
        assert_eq!(read(&lists(&[], &[])), None);
    }

    #[test]
    fn a_name_that_no_variable_can_have_is_the_shells() {
        let stored = lists(&["/bin/sh", "-c", "report --at $(date)"], &[]);
        let [command, args] = &stored;
        let shown = read(&stored).unwrap();
        let line = "report --at $(date)".to_owned();
        assert_eq!(shown, StartCommand::Shell { line });
        assert_eq!(process(&written(&shown)), process(&stored));

        let named = EnvVar {
            name: "date".to_owned(),
            ..EnvVar::default()
        };
        let with = |env: &[EnvVar], env_from: &[EnvFromSource]| {
            StartCommand::of(command, args, env, env_from).unwrap()
        };
        for depends in [with(&[named], &[]), with(&[], &[EnvFromSource::default()])] {
            assert!(matches!(depends, StartCommand::Program { .. }));
        }
        let others = EnvFromSource {
            prefix: Some("DB_".to_owned()),
            ..EnvFromSource::default()
        };
        assert_eq!(with(&[], &[others]), shown);
    }

    #[test]
    fn a_line_with_a_variable_of_any_name_is_not_shown_as_the_shells() {
        let all_keys = [EnvFromSource::default()];
        for (line, shell) in [
            ("echo $(foo-bar)", false),
            ("echo $(foo.bar)", false),
            ("echo $(PORT)", false),
            // No key of a ConfigMap or a Secret has a space.
            ("echo $(date +%F)", true),
        ] {
            let [command, args] = lists(&["/bin/sh", "-c", line], &[]);
            let shown = StartCommand::of(&command, &args, &[], &all_keys).unwrap();
            assert_eq!(matches!(shown, StartCommand::Shell { .. }), shell, "{line}");
        }
    }

    /// A stored `$$` may come back shorter. The process gets the same.
    #[test]
    fn an_escaped_line_reads_as_what_runs() {
        for (stored, line) in [
            ("echo $$HOME", "echo $HOME"),
            ("echo $$(PORT)", "echo $(PORT)"),
            ("kill $$$$", "kill $$"),
        ] {
            let stored = lists(&["/bin/sh", "-c", stored], &[]);
            let command = read(&stored).unwrap();
            let shown = StartCommand::Shell {
                line: line.to_owned(),
            };
            assert_eq!(command, shown);
            assert_eq!(process(&written(&command)), process(&stored));
        }
    }
}
