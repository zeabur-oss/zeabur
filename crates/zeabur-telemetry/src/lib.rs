#![doc = include_str!("../README.md")]
#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

mod event;
mod local;
mod send;

pub use event::{
    AccessLimit, AppChangeSubmitted, Client, ClusterConnected, Connection, DatabaseKind, Day,
    DomainKind, Event, Feature, FeatureUsed, InstallationId, Mode, RestoreKind, SignedIn, Source,
    Submitted, UpdatePolicy,
};
pub use local::{LocalId, Platform, Random, standard_dir, standard_dir_on};
pub use send::{ENDPOINT, Id, PROJECT_KEY, Sender, Show, Switch, do_not_track, do_not_track_in};
