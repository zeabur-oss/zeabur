//! What a new workload or disk starts with when nothing else gives a value.
//!
//! A catalog template brings its own requests, limits and disk sizes. These hold for any other
//! image, and for a container that sets none. Measured use moves them afterwards: the Vertical
//! Pod Autoscaler's suggestions and `OOMKilled` in the usage views.

/// The CPU a new container reserves: an idle web process, so that a small node fits many.
pub const CPU: &str = "20m";

/// The memory a new container reserves.
pub const MEMORY: &str = "128Mi";

/// The memory a new container may use before the kernel stops it. A fixed limit keeps one
/// container from taking its neighbours' memory; `OOMKilled` says when it is too low.
pub const MEMORY_LIMIT: &str = "256Mi";

/// The size of a new disk.
pub const DISK: &str = "1Gi";
