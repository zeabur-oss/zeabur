#![doc = include_str!("../README.md")]
#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

pub mod client;
pub mod cookie;
pub mod flow;
mod http;
pub mod passkey;
pub mod session;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod url;
