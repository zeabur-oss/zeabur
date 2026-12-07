//! Kubernetes quantities [k8s-quantity]: `250m`, `2`, `512Mi`, `1.5Gi`, `1e3`.
//!
//! [k8s-quantity]: https://kubernetes.io/docs/reference/kubernetes-api/common-definitions/quantity/

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A quantity in `unit`s (10^`exponent` of the base: −3 for millicores, 0 for bytes), rounded up.
/// `None` when it is not a Kubernetes quantity [k8s-quantity].
///
/// [k8s-quantity]: https://kubernetes.io/docs/reference/kubernetes-api/common-definitions/quantity/
fn parse(quantity: &str, exponent: i32) -> Option<u64> {
    let text = quantity.trim();
    let split = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '+'))
        .unwrap_or(text.len());
    let (number, suffix) = text.split_at_checked(split)?;
    let number = number.strip_prefix('+').unwrap_or(number);
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }
    let digits = format!("{whole}{fraction}");
    let mantissa: u128 = digits.parse().ok()?;
    let fraction_digits = i32::try_from(fraction.len()).ok()?;
    let (multiplier, power): (u128, i32) = match suffix {
        "" => (1, 0),
        "n" => (1, -9),
        "u" => (1, -6),
        "m" => (1, -3),
        "k" => (1, 3),
        "M" => (1, 6),
        "G" => (1, 9),
        "T" => (1, 12),
        "P" => (1, 15),
        "E" => (1, 18),
        "Ki" => (1 << 10, 0),
        "Mi" => (1 << 20, 0),
        "Gi" => (1 << 30, 0),
        "Ti" => (1 << 40, 0),
        "Pi" => (1 << 50, 0),
        "Ei" => (1 << 60, 0),
        other => {
            // A decimal exponent: `1e3`, `5E-1`.
            let exp = other
                .strip_prefix(['e', 'E'])
                .and_then(|e| e.parse::<i32>().ok())?;
            (1, exp)
        }
    };
    let value = mantissa.checked_mul(multiplier)?;
    let shift = power.checked_sub(fraction_digits)?.checked_sub(exponent)?;
    let scaled = if shift >= 0 {
        value.checked_mul(10_u128.checked_pow(u32::try_from(shift).ok()?)?)?
    } else {
        let divisor = 10_u128.checked_pow(u32::try_from(-shift).ok()?)?;
        value.div_ceil(divisor)
    };
    u64::try_from(scaled).ok()
}

/// CPU in millicores (`250m` → 250, `2` → 2000, `250000000n` → 250).
#[must_use]
pub fn millicores(quantity: &str) -> Option<u64> {
    parse(quantity, -3)
}

/// Memory or storage in bytes (`512Mi`, `1G`).
#[must_use]
pub fn bytes(quantity: &str) -> Option<u64> {
    parse(quantity, 0)
}

/// `millicores` in canonical form: whole cores without a suffix (`2`), otherwise millicores
/// (`1500m`).
#[must_use]
pub fn of_millicores(millicores: u64) -> String {
    if millicores % 1000 == 0 {
        (millicores / 1000).to_string()
    } else {
        format!("{millicores}m")
    }
}

/// `bytes` in canonical form: the largest binary suffix that divides it (`512Mi`, `8Gi`), or
/// plain bytes.
#[must_use]
pub fn of_bytes(bytes: u64) -> String {
    ["Ei", "Pi", "Ti", "Gi", "Mi", "Ki"]
        .iter()
        .zip((1..=6).rev())
        .find_map(|(suffix, power)| {
            let unit = 1_u64 << (10 * power);
            (bytes != 0 && bytes.is_multiple_of(unit)).then(|| format!("{}{suffix}", bytes / unit))
        })
        .unwrap_or_else(|| bytes.to_string())
}

/// Amounts of resources by name, core/v1 `ResourceList` [k8s-resource-list].
///
/// Each of `cpu`, `memory`, `pods` and the like is a quantity string. A list Zeabur adds up
/// writes each total in canonical form (`1500m`, `8Gi`).
///
/// [k8s-resource-list]: https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/pod-v1/#resources
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(transparent)]
pub struct ResourceList(pub BTreeMap<String, String>);

impl ResourceList {
    /// CPU and memory as amounts.
    #[must_use]
    pub fn amounts(cpu_millicores: u64, memory_bytes: u64) -> Self {
        Self(BTreeMap::from([
            ("cpu".to_owned(), of_millicores(cpu_millicores)),
            ("memory".to_owned(), of_bytes(memory_bytes)),
        ]))
    }

    /// CPU and memory as written, each left out when absent.
    #[must_use]
    pub fn written(cpu: Option<String>, memory: Option<String>) -> Self {
        Self(
            [("cpu", cpu), ("memory", memory)]
                .into_iter()
                .filter_map(|(name, quantity)| Some((name.to_owned(), quantity?)))
                .collect(),
        )
    }

    /// This list with `pods`.
    #[must_use]
    pub fn with_pods(mut self, pods: u64) -> Self {
        self.0.insert("pods".to_owned(), pods.to_string());
        self
    }

    /// CPU in millicores; `None` when absent or not a quantity.
    #[must_use]
    pub fn cpu_millicores(&self) -> Option<u64> {
        self.0.get("cpu").and_then(|q| millicores(q))
    }

    /// Memory in bytes; `None` when absent or not a quantity.
    #[must_use]
    pub fn memory_bytes(&self) -> Option<u64> {
        self.0.get("memory").and_then(|q| bytes(q))
    }

    /// Pods; `None` when absent or not a count.
    #[must_use]
    pub fn pods(&self) -> Option<u64> {
        self.0.get("pods").and_then(|q| q.trim().parse().ok())
    }

    /// The quantity of `name` as written.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    /// Nothing is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantities_parse_in_every_suffix_and_round_up() {
        assert_eq!(millicores("250m"), Some(250));
        assert_eq!(millicores("2"), Some(2000));
        assert_eq!(millicores("0.5"), Some(500));
        assert_eq!(millicores("250000000n"), Some(250));
        assert_eq!(millicores("1n"), Some(1), "rounded up");
        assert_eq!(millicores("1e3"), Some(1_000_000));
        assert_eq!(bytes("512Mi"), Some(512 << 20));
        assert_eq!(bytes("1.5Gi"), Some(3 << 29));
        assert_eq!(bytes("1G"), Some(1_000_000_000));
        assert_eq!(bytes("128974848"), Some(128_974_848));
        assert_eq!(bytes("12Kix"), None);
        assert_eq!(bytes(""), None);
        assert_eq!(bytes("Mi"), None);
    }

    #[test]
    fn a_canonical_quantity_reads_back_as_its_amount() {
        assert_eq!(of_millicores(2000), "2");
        assert_eq!(of_millicores(1500), "1500m");
        assert_eq!(of_bytes(8 << 30), "8Gi");
        assert_eq!(of_bytes(1000), "1000");
        assert_eq!(of_bytes(0), "0");
        for amount in [
            0,
            1,
            999,
            1000,
            1024,
            1536,
            3 << 29,
            128_974_848,
            u64::MAX >> 4,
        ] {
            assert_eq!(millicores(&of_millicores(amount)), Some(amount), "{amount}");
            assert_eq!(bytes(&of_bytes(amount)), Some(amount), "{amount}");
        }
    }

    #[test]
    fn a_list_reads_its_amounts_and_none_for_what_is_not_one() {
        let list = ResourceList::written(Some("250m".to_owned()), Some("1.5Gi".to_owned()));
        assert_eq!(
            (list.cpu_millicores(), list.memory_bytes()),
            (Some(250), Some(3 << 29))
        );
        let odd = ResourceList::written(Some("a lot".to_owned()), None);
        assert_eq!(
            (odd.get("cpu"), odd.cpu_millicores()),
            (Some("a lot"), None)
        );
        assert_eq!(odd.get("memory"), None);
        assert_eq!(
            serde_json::to_value(ResourceList::amounts(3500, 8 << 30).with_pods(110)).unwrap(),
            serde_json::json!({"cpu": "3500m", "memory": "8Gi", "pods": "110"})
        );
    }
}
