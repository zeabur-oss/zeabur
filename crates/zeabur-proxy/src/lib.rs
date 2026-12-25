#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

pub mod access;
mod audit;
pub mod logs;
pub mod metrics;
pub mod namespace;
pub mod reject;
pub mod requests;
pub mod rules;
pub mod server;
pub mod tls;
mod upstream;
