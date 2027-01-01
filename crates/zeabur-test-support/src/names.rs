use std::fmt::Debug;

use serde::Serialize;
use serde_json::{Value, json};
use strum::VariantArray;

/// Checks that `name` gives each variant of `T` the name serde writes.
///
/// # Panics
///
/// When a name differs.
pub fn assert_serde_names<T, N>(name: impl Fn(T) -> N)
where
    T: VariantArray + Serialize + Copy,
    N: Debug,
    Value: PartialEq<N>,
{
    for &variant in T::VARIANTS {
        assert_eq!(json!(variant), name(variant));
    }
}
