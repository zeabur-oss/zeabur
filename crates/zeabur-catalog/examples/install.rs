//! Prints the Helm commands that install the component of a `components/<id>.json` of Zeabur
//! Catalog's API, as `zeaburctl components export --format helm` does, with each
//! `<input>=<value>` given filling that input's placeholder. The development cluster
//! (`cargo xtask dev-cluster`, `xtask/src/dev_cluster/catalog.rs`) runs them:
//!
//! ```sh
//! curl -fsSo keel.json https://oss-catalog.zeabur.com/v1/components/keel.json
//! cargo run -q -p zeabur-catalog --example install -- keel.json single-node | bash
//! ```

use std::error::Error;
use std::io::Write as _;

use zeabur_catalog::api::ComponentFile;
use zeabur_catalog::install::{InstallFormat, guide};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, profile, inputs @ ..] = args.as_slice() else {
        return Err("usage: install <components/<id>.json> <profile> [<input>=<value>...]".into());
    };
    let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let file: ComponentFile = serde_json::from_slice(&bytes).map_err(|e| format!("{file}: {e}"))?;
    let component = &file.id;
    let mut text = guide(&file, profile, "zeabur")?
        .formats
        .into_iter()
        .find(|f| f.format == InstallFormat::Helm)
        .map_or_default(|f| f.text);
    for input in inputs {
        let Some((name, value)) = input.split_once('=') else {
            return Err(format!("{input}: not <input>=<value>").into());
        };
        // A shell argument (`'<name>'`), or a YAML value in a values file (`<name>`).
        let argument = format!("'<{name}>'");
        let yaml = format!("<{name}>");
        if !text.contains(&yaml) {
            return Err(format!("{component} takes no input {name}").into());
        }
        text = text.replace(&argument, &format!("'{}'", value.replace('\'', r"'\''")));
        text = text.replace(&yaml, &serde_json::to_string(value)?);
    }
    std::io::stdout().write_all(text.as_bytes())?;
    Ok(())
}
