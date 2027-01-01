#![doc = include_str!("../README.md")]
#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "test support, a dev-dependency only"
)]

#[cfg(feature = "allocations")]
pub mod allocations;
/// Loads the language-neutral test cases and compares results with them.
pub mod fixtures;
/// Compares the derived names of enum variants with serde's.
pub mod names;
#[cfg(feature = "sandbox")]
pub mod sandbox;
#[cfg(feature = "scene")]
pub mod scene;
#[cfg(feature = "tls")]
pub mod tls;
#[cfg(feature = "sandbox")]
pub mod wait;
