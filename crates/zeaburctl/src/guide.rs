//! `zeaburctl guide`: the steps and rules for an agent, compiled into the binary so they match its
//! version.

use clap::ValueEnum;

use crate::output;

/// Options of `zeaburctl guide`.
#[derive(Debug, clap::Args)]
pub(crate) struct GuideArgs {
    /// The topic to print. Without one, print the topics and the rules.
    #[arg(value_enum)]
    topic: Option<Topic>,
}

/// A topic of the guide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Topic {
    /// How Zeabur OSS maps to Kubernetes objects, and the kubectl commands to read, wait and check.
    Kubernetes,
    /// Install Zeabur OSS on a new server or in an existing cluster.
    Install,
    /// Deploy a Zeabur Catalog template or a YAML file into a project.
    Deploy,
    /// Upload a folder to a service and build it.
    Upload,
    /// Install a cluster component, such as cert-manager.
    Components,
    /// Change an object that you did not deploy.
    Change,
    /// Check the cluster's health and the versions.
    Check,
    /// What the commands print, and their exit codes.
    Output,
}

impl Topic {
    /// The topic as `zeaburctl guide <topic>` names it.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Kubernetes => "kubernetes",
            Self::Install => "install",
            Self::Deploy => "deploy",
            Self::Upload => "upload",
            Self::Components => "components",
            Self::Change => "change",
            Self::Check => "check",
            Self::Output => "output",
        }
    }

    /// The topic's Markdown.
    pub(crate) const fn text(self) -> &'static str {
        match self {
            Self::Kubernetes => include_str!("guide/kubernetes.md"),
            Self::Install => include_str!("guide/install.md"),
            Self::Deploy => include_str!("guide/deploy.md"),
            Self::Upload => include_str!("guide/upload.md"),
            Self::Components => include_str!("guide/components.md"),
            Self::Change => include_str!("guide/change.md"),
            Self::Check => include_str!("guide/check.md"),
            Self::Output => include_str!("guide/output.md"),
        }
    }
}

/// The rules for every task, printed by `zeaburctl guide`.
pub(crate) const RULES: &str = include_str!("guide/rules.md");

pub(crate) fn run(args: &GuideArgs) {
    match args.topic {
        Some(topic) => output::report(topic.text()),
        None => output::report(&index()),
    }
}

/// The version, the topics with one line each, and the rules.
fn index() -> String {
    let topics: Vec<String> = Topic::value_variants()
        .iter()
        .filter_map(ValueEnum::to_possible_value)
        .map(|value| {
            let help = value.get_help().map_or_default(ToString::to_string);
            format!("  {:<11} {help}", value.get_name())
        })
        .collect();
    format!(
        "zeaburctl {}: deploy, change and check Zeabur OSS on a Kubernetes cluster, with the \
         person's own kubeconfig.\n\nTopics (zeaburctl guide <topic>):\n{}\n\n{RULES}",
        env!("CARGO_PKG_VERSION"),
        topics.join("\n"),
    )
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;
    use clap::error::ErrorKind;

    use super::*;
    use crate::Args;

    /// The `program` command lines in the fenced blocks of `text`, split into words: `\`
    /// continuations joined, a leading `sudo` and a trailing pipe or redirect left out.
    fn commands(text: &str, program: &str) -> Vec<Vec<String>> {
        let mut found = Vec::new();
        let mut fenced = false;
        let mut pending = String::new();
        for line in text.lines().map(str::trim) {
            if line.starts_with("```") {
                fenced = !fenced;
                continue;
            }
            if !fenced {
                continue;
            }
            if let Some(head) = line.strip_suffix('\\') {
                pending.push_str(head);
                continue;
            }
            pending.push_str(line);
            let full = std::mem::take(&mut pending);
            let full = full.strip_prefix("sudo ").unwrap_or(&full);
            if full
                .strip_prefix(program)
                .is_some_and(|rest| rest.starts_with(' '))
            {
                let command = full.split(" | ").next().unwrap_or_default();
                let command = command.split(" > ").next().unwrap_or_default();
                found.push(words(command));
            }
        }
        found
    }

    /// Splits on spaces, keeping double-quoted words whole.
    fn words(command: &str) -> Vec<String> {
        let mut words = Vec::new();
        let mut word = String::new();
        let mut quoted = false;
        for ch in command.chars() {
            match ch {
                '"' => quoted = !quoted,
                ' ' if !quoted => words.push(std::mem::take(&mut word)),
                _ => word.push(ch),
            }
        }
        words.push(word);
        words.retain(|word| !word.is_empty());
        words
    }

    fn texts() -> impl Iterator<Item = &'static str> {
        Topic::value_variants()
            .iter()
            .map(|topic| topic.text())
            .chain([RULES])
    }

    /// Every `zeaburctl` line in the guide parses, so the guide keeps up with the commands.
    #[test]
    fn every_command_in_the_guide_parses() {
        let found: Vec<_> = texts()
            .flat_map(|text| commands(text, "zeaburctl"))
            .collect();
        assert!(!found.is_empty(), "the guide shows zeaburctl commands");
        for args in found {
            if let Err(error) = Args::try_parse_from(&args) {
                assert_eq!(error.kind(), ErrorKind::DisplayVersion, "{args:?}: {error}");
            }
        }
    }

    /// Every `kubectl` line in the guide that reaches a cluster names the context, as the rules
    /// ask, so a copied line never acts on whichever cluster happens to be current. Only
    /// `kubectl config get-contexts`, which reads the kubeconfig to find the context, has none.
    #[test]
    fn every_kubectl_command_in_the_guide_names_a_context() {
        let found: Vec<_> = texts().flat_map(|text| commands(text, "kubectl")).collect();
        assert!(!found.is_empty(), "the guide shows kubectl commands");
        for args in found {
            let lists_contexts = args
                .get(1..3)
                .is_some_and(|words| words == ["config", "get-contexts"]);
            assert!(
                lists_contexts || args.iter().any(|word| word == "--context"),
                "{args:?}"
            );
        }
    }

    /// The check topic teaches the agent to find out who it is and what it may do before a change.
    #[test]
    fn the_check_topic_checks_identity_and_rights() {
        let found = commands(Topic::Check.text(), "kubectl");
        for verb in [["auth", "whoami"], ["auth", "can-i"]] {
            assert!(
                found
                    .iter()
                    .any(|args| args.get(1..3).is_some_and(|words| words == verb)),
                "zeaburctl guide check runs kubectl {}",
                verb.join(" ")
            );
        }
    }

    #[test]
    fn continuations_sudo_pipes_and_redirects_are_one_command() {
        let text =
            "```sh\nsudo zeaburctl doctor \\\n  --context \"prod one\" | jq . > out.json\n```\n";
        assert_eq!(
            commands(text, "zeaburctl"),
            [["zeaburctl", "doctor", "--context", "prod one"]]
        );
    }

    /// An unknown topic is an invalid command line, which exits 2 and lists the topics.
    #[test]
    fn an_unknown_topic_lists_the_topics() {
        let error =
            Args::try_parse_from(["zeaburctl", "guide", "nope"]).expect_err("nope is not a topic");
        assert_eq!(error.kind(), ErrorKind::InvalidValue);
        assert_eq!(error.exit_code(), 2);
        assert!(error.to_string().contains("deploy"), "{error}");
    }

    #[test]
    fn a_topics_name_is_its_command_line_value() {
        for topic in Topic::value_variants() {
            let value = topic.to_possible_value().expect("every topic has a name");
            assert_eq!(topic.name(), value.get_name());
        }
    }

    #[test]
    fn the_index_lists_every_topic_and_the_rules() {
        let index = index();
        for topic in Topic::value_variants() {
            let name = topic.to_possible_value().expect("every topic has a name");
            assert!(index.contains(name.get_name()), "{index}");
        }
        assert!(index.contains(RULES));
    }
}
