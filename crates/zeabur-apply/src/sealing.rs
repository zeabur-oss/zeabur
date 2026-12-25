//! What the server seals with its plan key: values a person never saw that a plan carries to its
//! apply ([`crate::Sealer`]), and the state of the GitHub App manifest flow.
//!
//! A sealed value is `<prefix><sealed>`: JSON, encrypted and authenticated with AES-256-GCM
//! [sp800-38d] under a key only the server holds, as an AEAD [rfc5116], then base64url without
//! padding. It is encrypted, not only signed, because it may hold a Secret value: it travels
//! through the browser, its history and logs, and must not carry that value in a readable form.
//! The prefix is the associated data, so a value sealed for one use never opens as another's.
//! Nothing is stored on the server.
//!
//! [rfc5116]: https://www.rfc-editor.org/rfc/rfc5116
//! [sp800-38d]: https://doi.org/10.6028/NIST.SP.800-38D

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use zeabur_core::crypto::{RandomError, hmac_sha256, open, random, seal};
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::jiff::{RoundMode, SignedDuration, Timestamp, TimestampRound, Unit};

/// How long a sealed value opens after it was sealed, in seconds.
pub const LIFETIME_SECONDS: i64 = 600;

/// `now` to the whole second, as a plan records when it was made and an evidence bundle when it
/// was read.
///
/// # Errors
///
/// When the time rounded is out of range.
pub fn whole_second(now: Timestamp) -> Result<Timestamp, Box<Problem>> {
    now.round(
        TimestampRound::new()
            .smallest(Unit::Second)
            .mode(RoundMode::Trunc),
    )
    .map_err(|_overflow| clock_problem())
}

/// When a value sealed at `now` expires: [`LIFETIME_SECONDS`] later.
///
/// # Errors
///
/// When that is past the last time Zeabur can represent.
pub fn expiry(now: Timestamp) -> Result<Timestamp, Box<Problem>> {
    now.checked_add(SignedDuration::from_secs(LIFETIME_SECONDS))
        .map_err(|_overflow| clock_problem())
}

fn clock_problem() -> Box<Problem> {
    Box::new(Problem::new(
        Kind::Internal,
        "The server clock is too far in the future, so Zeabur could not date what it made.",
    ))
}

/// The key values are sealed with (AES-256-GCM, 32 bytes).
#[derive(Clone)]
pub struct PlanKey([u8; 32]);

impl fmt::Debug for PlanKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PlanKey(…)")
    }
}

impl PlanKey {
    /// A fresh random key. Local mode makes one per start, so sealed values die with the process.
    ///
    /// # Errors
    ///
    /// When the system random number generator fails.
    pub fn random() -> Result<Self, RandomError> {
        Ok(Self(random::<32>()?))
    }

    /// A key from stored bytes (the in-cluster server keeps one in a Secret).
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// A separate key for `purpose`, so the plan key itself is used only for sealing.
    #[must_use]
    pub fn derive(&self, purpose: &str) -> [u8; 32] {
        hmac_sha256(&self.0, purpose.as_bytes())
    }
}

/// Why a sealed value does not open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TokenError {
    /// It is not a value Zeabur sealed.
    #[error("the sealed value is malformed")]
    Malformed,
    /// It does not open: it was altered, or made under another key.
    #[error("the sealed value was altered or is not from this server")]
    Altered,
    /// It is past its expiry.
    #[error("the sealed value expired")]
    Expired,
}

/// Seals any claims under `prefix`, which is also the associated data: a value sealed under one
/// prefix never opens under another.
///
/// # Errors
///
/// When the system random number generator fails.
pub fn sign_as<T: serde::Serialize>(
    key: &PlanKey,
    prefix: &str,
    claims: &T,
) -> Result<String, RandomError> {
    let json = serde_json::to_vec(claims).unwrap_or_default();
    let sealed = seal(&key.0, prefix.as_bytes(), &json)?;
    Ok(format!("{prefix}{}", URL_SAFE_NO_PAD.encode(sealed)))
}

/// The claims sealed under `prefix` by [`sign_as`]; the caller checks their expiry.
///
/// # Errors
///
/// [`TokenError::Malformed`] or [`TokenError::Altered`].
pub fn open_as<T: serde::de::DeserializeOwned>(
    key: &PlanKey,
    prefix: &str,
    token: &str,
) -> Result<T, TokenError> {
    let rest = token.strip_prefix(prefix).ok_or(TokenError::Malformed)?;
    let sealed = URL_SAFE_NO_PAD
        .decode(rest)
        .map_err(|_e| TokenError::Malformed)?;
    let json = open(&key.0, prefix.as_bytes(), &sealed).ok_or(TokenError::Altered)?;
    serde_json::from_slice(&json).map_err(|_e| TokenError::Malformed)
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;

    const PREFIX: &str = "t1.";

    #[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
    struct Claims {
        person: String,
        password: String,
    }

    fn claims() -> Claims {
        Claims {
            person: "alice".to_owned(),
            password: "s3cr3t-p4ssw0rd-value".to_owned(),
        }
    }

    #[test]
    fn a_sealed_value_opens_under_its_own_key_and_prefix_only() {
        let key = PlanKey::random().unwrap();
        let token = sign_as(&key, PREFIX, &claims()).unwrap();
        assert_eq!(open_as::<Claims>(&key, PREFIX, &token).unwrap(), claims());
        let elsewhere = PlanKey::random().unwrap();
        assert_eq!(
            open_as::<Claims>(&elsewhere, PREFIX, &token),
            Err(TokenError::Altered)
        );
        let other = format!("t2.{}", token.strip_prefix(PREFIX).unwrap());
        assert_eq!(
            open_as::<Claims>(&key, "t2.", &other),
            Err(TokenError::Altered)
        );
        assert_eq!(
            open_as::<Claims>(&key, PREFIX, "nope"),
            Err(TokenError::Malformed)
        );
        let sealed = URL_SAFE_NO_PAD
            .decode(token.strip_prefix(PREFIX).unwrap())
            .unwrap();
        for i in 0..sealed.len() {
            let mut altered = sealed.clone();
            if let Some(byte) = altered.get_mut(i) {
                *byte ^= 0x01;
            }
            let forged = format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(&altered));
            assert_eq!(
                open_as::<Claims>(&key, PREFIX, &forged),
                Err(TokenError::Altered),
                "byte {i}"
            );
        }
    }

    #[test]
    fn a_secret_value_never_appears_in_the_sealed_value() {
        let key = PlanKey::random().unwrap();
        let token = sign_as(&key, PREFIX, &claims()).unwrap();
        let bytes = URL_SAFE_NO_PAD
            .decode(token.strip_prefix(PREFIX).unwrap())
            .unwrap();
        let needle = claims().password.into_bytes();
        assert!(!bytes.windows(needle.len()).any(|w| w == needle.as_slice()));
        assert!(!bytes.windows(5).any(|w| w == b"alice"));
    }
}
