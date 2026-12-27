//! The API's description and the web client made from it: `zeabur-api`'s test writes
//! `crates/zeabur-api/openapi.yaml` when `ZEABUR_UPDATE_OPENAPI` is set, and `bun run gen:api`
//! turns it into `web/src/api/zeabur.ts` and the field rules `web/src/api/rules.ts`. Only the
//! description is committed and checked for drift in CI.

use std::path::{Path, PathBuf};

use crate::output;
use crate::process::{BUILD, Cmd, on_path};

/// Updates the description from the handlers and refreshes the local web client.
pub(crate) fn generate() -> Result<(), String> {
    if !on_path("bun") {
        return Err("bun is not on PATH; run this inside `nix develop`".to_owned());
    }
    let root = root();
    if !root.join("web/node_modules").is_dir() {
        return Err("web/node_modules is missing; run `bun ci` in web/ first".to_owned());
    }
    Cmd::new("cargo", BUILD)
        .args([
            "nextest",
            "run",
            "--locked",
            "-p",
            "zeabur-api",
            "committed",
        ])
        .env("ZEABUR_UPDATE_OPENAPI", "1")
        .current_dir(&root)
        .run()?;
    Cmd::new("bun", BUILD)
        .args(["run", "gen:api"])
        .current_dir(root.join("web"))
        .run()?;
    output::say(
        "updated crates/zeabur-api/openapi.yaml, web/src/api/zeabur.ts and web/src/api/rules.ts",
    );
    Ok(())
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}
