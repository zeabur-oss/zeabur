//! The API's description: `zeabur-api`'s test writes `crates/zeabur-api/openapi.yaml` when
//! `ZEABUR_UPDATE_OPENAPI` is set, and fails when it is stale. The web client is made from it by
//! `web/scripts/gen-api.ts`.

use std::path::Path;

use crate::process::{BUILD, Cmd};

/// Rewrites the description from the handlers.
pub(crate) fn generate() -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent();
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
        .current_dir(root.unwrap_or_else(|| Path::new(".")))
        .run()
}
