//! Prints the Helm commands that install the component of a `components/<id>.json` of Zeabur
//! Catalog's API, as `zeaburctl components export --format helm` does. Each
//! `<release>:<path>=<value>` given sets a value of that release with `--set-json`, where the
//! value is JSON or else a string. Each `<key>=<value>` fills the placeholder `<key>` of a Secret
//! key. The development cluster (`cargo xtask dev-cluster`, `xtask/src/dev_cluster/catalog.rs`)
//! runs them:
//!
//! ```sh
//! curl -fsSo zeabur-builder.json https://oss-catalog.zeabur.com/v2/components/zeabur-builder.json
//! cargo run -q -p zeabur-catalog --example install -- zeabur-builder.json \
//!   zot:service.clusterIP=10.43.0.50 | bash
//! ```

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "example, not shipped"
)]

use std::error::Error;
use std::io::Write as _;

use serde_json::Value;
use zeabur_catalog::api::ComponentFile;
use zeabur_catalog::install::{InstallFormat, guide};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, given @ ..] = args.as_slice() else {
        return Err(
            "usage: install <components/<id>.json> [<release>:<path>=<value>|<key>=<value>...]"
                .into(),
        );
    };
    let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let file: ComponentFile = serde_json::from_slice(&bytes).map_err(|e| format!("{file}: {e}"))?;
    let component = &file.id;
    let mut text = guide(
        &file,
        zeabur_catalog::zeabur::Site {
            namespace: "zeabur",
            public_url: "",
        },
    )?
    .formats
    .into_iter()
    .find(|f| f.format == InstallFormat::Helm)
    .map_or_default(|f| f.text);
    for arg in given {
        let Some((name, value)) = arg.split_once('=') else {
            return Err(format!("{arg}: not <release>:<path>=<value> or <key>=<value>").into());
        };
        if let Some((release, path)) = name.split_once(':') {
            let json = serde_json::from_str::<Value>(value)
                .unwrap_or_else(|_| Value::String(value.to_owned()));
            let command = format!("helm upgrade --install {release} ");
            let Some(at) = text.find(&command) else {
                return Err(format!("{component} has no chart release {release}").into());
            };
            let end = text
                .get(at..)
                .and_then(|rest| rest.find('\n'))
                .map_or(text.len(), |n| at + n + 1);
            let set = format!("{path}={json}").replace('\'', r"'\''");
            text.insert_str(end, &format!("  --set-json '{set}' \\\n"));
            continue;
        }
        // A shell argument (`'<name>'`), or a YAML value in a values file (`<name>`).
        let argument = format!("'<{name}>'");
        let yaml = format!("<{name}>");
        if !text.contains(&yaml) {
            return Err(format!("{component} has no placeholder <{name}>").into());
        }
        text = text.replace(&argument, &format!("'{}'", value.replace('\'', r"'\''")));
        text = text.replace(&yaml, &serde_json::to_string(value)?);
    }
    std::io::stdout().write_all(text.as_bytes())?;
    Ok(())
}
