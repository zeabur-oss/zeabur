//! Scores labels-only, controller-only and the projection against the hand-labelled cases of
//! `fixtures/recovery` (see its README) and prints the scores and the mismatches.
//!
//! ```sh
//! cargo run -p zeabur-graph --example recovery-bench
//! ```

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "example, not shipped; the corpus holds Kubernetes objects of any kind"
)]
#![expect(
    clippy::print_stdout,
    reason = "a development tool that prints a report"
)]

use std::path::Path;
use std::process::ExitCode;

#[path = "../tests/benchmark/mod.rs"]
mod benchmark;

fn main() -> ExitCode {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/recovery");
    match benchmark::load(&dir).and_then(|cases| benchmark::report(&cases)) {
        Ok(report) => {
            print!("{report}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("{error}");
            ExitCode::FAILURE
        }
    }
}
