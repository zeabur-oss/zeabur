//! The English sentence of a gap's message, and of a diagnosis's cause and fix.
//!
//! `sentences.json` is made from the web interface's catalogue, `web/src/i18n/server/en.ts`, by
//! `bun web/src/test/cli-sentences.ts`. A test of the web interface fails when it is out of date.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;
use zeabur_model::Message;

use crate::doctor::with_params;

/// One wording of a sentence. The first whose `when` holds is the one to print.
#[derive(Debug, Deserialize)]
struct Wording {
    /// The value a parameter has: `""` for none, `","` for a list of several, `">1"` for a number
    /// of several.
    #[serde(default)]
    when: BTreeMap<String, String>,
    /// The sentence, with `{name}` for the parameter `name`, and `{name and}` for a list whose
    /// last item follows "and".
    text: String,
}

static SENTENCES: LazyLock<BTreeMap<String, Vec<Wording>>> =
    LazyLock::new(|| serde_json::from_str(include_str!("sentences.json")).unwrap_or_default());

impl Wording {
    fn holds(&self, params: &BTreeMap<String, String>) -> bool {
        self.when.iter().all(|(name, wanted)| {
            let value = params.get(name).map_or("", String::as_str);
            match wanted.as_str() {
                "" => matches!(value, "" | "none"),
                "," => value.contains(','),
                ">1" => value.parse::<u64>().is_ok_and(|n| n > 1),
                wanted => value == wanted,
            }
        })
    }

    fn fill(&self, params: &BTreeMap<String, String>) -> String {
        let mut parts = self.text.split('{');
        let mut out = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            let (name, after) = part.split_once('}').unwrap_or((part, ""));
            let (name, last) = match name.strip_suffix(" and") {
                Some(name) => (name, " and "),
                None => (name, ", "),
            };
            let value = params.get(name).map_or("", String::as_str);
            match value.rsplit_once(',') {
                Some((before, item)) if self.when.get(name).is_some_and(|wanted| wanted == ",") => {
                    out.push_str(&before.replace(',', ", "));
                    out.push_str(last);
                    out.push_str(item);
                }
                _ => out.push_str(value),
            }
            out.push_str(after);
        }
        out
    }
}

/// `message` as the web interface says it in English; its key and values when it has no sentence.
pub(crate) fn sentence(message: &Message) -> String {
    SENTENCES
        .get(&message.key)
        .and_then(|wordings| wordings.iter().find(|w| w.holds(&message.params)))
        .map_or_else(
            || with_params(message.key.clone(), &message.params),
            |wording| wording.fill(&message.params),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_takes_the_wording_its_values_ask_for() {
        let route = Message::new("gap.danglingRoute.noService")
            .with("kind", "Ingress")
            .with("route", "web");
        for (services, end) in [
            ("api", "Service api, which doesn't exist in this project."),
            (
                "api,db",
                "Services api, db, which don't exist in this project.",
            ),
        ] {
            let said = sentence(&route.clone().with("services", services));
            assert_eq!(said, format!("Ingress web sends traffic to {end}"));
        }
        let open = Message::new("gap.noNetworkPolicy").with("services", "api,db,web");
        assert_eq!(
            sentence(&open),
            "No NetworkPolicy limits incoming connections to api, db and web."
        );
        let missing = Message::new("diagnosis.configMissing.cause.object")
            .with("container", "web")
            .with("name", "{key}");
        assert_eq!(
            sentence(&missing.clone().with("object", "Secret")),
            "web can't start: secret {key} doesn't exist."
        );
        assert_eq!(
            sentence(&missing.with("object", "ConfigMap")),
            "web can't start: config file {key} doesn't exist."
        );
        let silent = Message::new("diagnosis.nodeSilent.cause").with("node", "a");
        for (nodes, said) in [
            ("1", "a stopped reporting to the cluster."),
            ("3", "3 servers stopped reporting to the cluster."),
        ] {
            assert_eq!(sentence(&silent.clone().with("nodes", nodes)), said);
        }
    }
}
