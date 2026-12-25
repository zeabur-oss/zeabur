//! How admin accounts sign in: Zeabur Identity's install-wide settings, kept in its ConfigMap
//! `zeabur-identity-settings` and read by Zeabur Identity at each sign-in and refresh.
//!
//! - `teams`: `single` (the default) or `multiple`. With several teams, an idle admin session ends
//!   after 15 minutes instead of an hour.
//! - `admin-sign-in`: `any`, `two-factor` (the default), `passkey` or `device-bound-passkey`. With
//!   the last, admin accounts sign in only with a device-bound passkey, and an idle admin session
//!   ends after 15 minutes. NIST SP 800-63B-4 allows synced passkeys up to AAL2 only ([sp800-63b]).
//!   The authenticator reports whether a passkey can be synced, and nothing verifies it. Zeabur
//!   writes `two-factor` and `device-bound-passkey`; the other two are set by hand and stay until a
//!   person turns on device-bound passkeys.
//!
//! A value Zeabur Identity does not understand gives the stricter setting, and so it does here.
//! The ConfigMap is read and written as the person, so RBAC decides who may change it. Turning
//! on device-bound passkeys is refused unless the person is an admin account with one, so that
//! they can still sign in after it.
//!
//! Zeabur Identity does not read the older key `admin-aal3`. Zeabur does not put it into effect
//! by itself, because that could lock an administrator out: [`SignInSetting::admin_aal3_unread`]
//! reports it, and the next change of the setting removes it.
//!
//! [sp800-63b]: https://pages.nist.gov/800-63-4/sp800-63b.html

use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_kube::Cluster;
use zeabur_model::{AccessReview, ObjectReference};

use super::store::{Stored, can_change_config_map, read_config_map, write_config_map_keys};
use crate::error::{ApiError, Problems};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::members::handlers::you;
use crate::members::has_device_bound_passkey;

/// The ConfigMap Zeabur Identity reads its settings from, in its namespace.
pub const CONFIG_MAP: &str = "zeabur-identity-settings";
const TEAMS_KEY: &str = "teams";
const ADMIN_SIGN_IN_KEY: &str = "admin-sign-in";
/// The key before `admin-sign-in`, which Zeabur Identity does not read.
const OLD_AAL3_KEY: &str = "admin-aal3";

/// How many teams share the cluster.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Teams {
    /// One team. An idle admin session ends after an hour.
    Single,
    /// Several teams. An idle admin session ends after 15 minutes.
    Multiple,
}

impl Teams {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Multiple => "multiple",
        }
    }
}

/// The ways an admin account may sign in, from the weakest to the strictest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum AdminSignIn {
    /// Every way, a password alone included.
    Any,
    /// A passkey, a password with a code, or a provider that asks for a second factor.
    TwoFactor,
    /// Any passkey.
    Passkey,
    /// Only a passkey that is not synced to other devices.
    DeviceBoundPasskey,
}

/// How admin accounts sign in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SignInSetting {
    /// `settings/sign-in`.
    pub id: String,
    /// How many teams share the cluster.
    pub teams: Teams,
    /// The ways an admin account may sign in.
    pub admin_sign_in: AdminSignIn,
    /// Admin accounts sign in only with a device-bound passkey: `adminSignIn` is
    /// `device-bound-passkey`.
    pub admin_aal3: bool,
    /// The ConfigMap asks for device-bound passkeys only with the older key `admin-aal3`, which
    /// Zeabur Identity does not read, so it is not in effect.
    pub admin_aal3_unread: bool,
    /// The ConfigMap the settings are kept in.
    pub stored_in: ObjectReference,
    /// Whether the person may change them, as far as their RBAC rules in that namespace tell.
    pub can_change: AccessReview,
    /// Whether the person is an admin account with a device-bound passkey, which turning on
    /// `adminAal3` needs.
    pub device_bound_passkey: bool,
    /// The ConfigMap, when it could not be read.
    pub errors: Vec<Status>,
}

/// A change of how admin accounts sign in. A field left out stays as it is.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignInChange {
    /// How many teams share the cluster.
    #[serde(default)]
    pub teams: Option<Teams>,
    /// Admin accounts sign in only with a device-bound passkey. `false` gives the default,
    /// `two-factor`, and leaves `any` and `passkey` as they are.
    #[serde(default)]
    pub admin_aal3: Option<bool>,
}

/// The settings in the ConfigMap. A value that is not understood gives the stricter setting.
fn parse(stored: &Stored) -> (Teams, AdminSignIn) {
    let teams = match stored.get(TEAMS_KEY).map(str::trim) {
        None | Some("single") => Teams::Single,
        Some(_) => Teams::Multiple,
    };
    let admin_sign_in = match stored.get(ADMIN_SIGN_IN_KEY).map(str::trim) {
        Some("any") => AdminSignIn::Any,
        None | Some("two-factor") => AdminSignIn::TwoFactor,
        Some("passkey") => AdminSignIn::Passkey,
        Some(_) => AdminSignIn::DeviceBoundPasskey,
    };
    (teams, admin_sign_in)
}

/// Whether only the older key asks for device-bound passkeys.
fn aal3_unread(stored: &Stored) -> bool {
    stored.get(ADMIN_SIGN_IN_KEY).is_none()
        && !matches!(
            stored.get(OLD_AAL3_KEY).map(str::trim),
            None | Some("false")
        )
}

/// The keys `change` sets, and the older key it removes.
fn keys(stored: &Stored, change: &SignInChange) -> Vec<(&'static str, Option<&'static str>)> {
    let mut keys = Vec::new();
    if let Some(teams) = change.teams {
        keys.push((TEAMS_KEY, Some(teams.as_str())));
    }
    if let Some(on) = change.admin_aal3 {
        let by_hand = matches!(parse(stored).1, AdminSignIn::Any | AdminSignIn::Passkey);
        if on {
            keys.push((ADMIN_SIGN_IN_KEY, Some("device-bound-passkey")));
        } else if !by_hand {
            keys.push((ADMIN_SIGN_IN_KEY, Some("two-factor")));
        }
        keys.push((OLD_AAL3_KEY, None));
    }
    keys
}

async fn view(cluster: &dyn Cluster, namespace: &str) -> SignInSetting {
    let (stored, you) = futures_util::join!(
        read_config_map(cluster, namespace, CONFIG_MAP),
        you(cluster)
    );
    let (can_change, device_bound_passkey) = futures_util::join!(
        can_change_config_map(cluster, namespace, CONFIG_MAP, stored.object.is_some()),
        has_device_bound_passkey(cluster, namespace, &you)
    );
    let (teams, admin_sign_in) = parse(&stored);
    SignInSetting {
        id: "settings/sign-in".to_owned(),
        teams,
        admin_sign_in,
        admin_aal3: admin_sign_in == AdminSignIn::DeviceBoundPasskey,
        admin_aal3_unread: aal3_unread(&stored),
        stored_in: ObjectReference::complete("v1", "ConfigMap", Some(namespace), CONFIG_MAP),
        can_change,
        device_bound_passkey: device_bound_passkey.unwrap_or(false),
        errors: stored.errors.into_iter().collect(),
    }
}

/// How admin accounts sign in, and whether you may change it.
#[utoipa::path(get, path = "/api/v1/settings/sign-in", tag = "settings",
    operation_id = "getSignInSetting",
    responses((status = 200, body = SignInSetting),
              Problems<401>))]
pub(crate) async fn get_setting(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Json<SignInSetting> {
    Json(view(cluster.as_ref(), &state.settings.identity.namespace).await)
}

/// Changes how admin accounts sign in, by writing Zeabur Identity's settings ConfigMap as you
/// (created the first time). Who may: whoever may update (and create) the ConfigMap
/// `zeabur-identity-settings` in Zeabur Identity's namespace. Turning on `adminAal3` is refused
/// unless you are an admin account with a device-bound passkey.
#[utoipa::path(put, path = "/api/v1/settings/sign-in", tag = "settings",
    operation_id = "setSignInSetting",
    request_body = SignInChange,
    responses((status = 200, body = SignInSetting),
              Problems<403>,
              Problems<409>))]
pub(crate) async fn set(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(change): Json<SignInChange>,
) -> Result<Json<SignInSetting>, ApiError> {
    let cluster = cluster.as_ref();
    let namespace = state.settings.identity.namespace.as_str();
    if change.admin_aal3 == Some(true) {
        let you = you(cluster).await;
        if !has_device_bound_passkey(cluster, namespace, &you).await? {
            let mut problem = Problem::new(
                Kind::Conflict,
                "You have no device-bound passkey, so you could not sign in after this change.",
            );
            problem.summary = zeabur_core::message::Message::new("settings.signIn.noDeviceBound");
            problem.fix_for_occasion(
                "Add a passkey kept on a security key or this device, then try again.",
                zeabur_core::message::Message::new("settings.signIn.noDeviceBound.fix"),
            );
            return Err(ApiError::from(problem));
        }
    }
    let stored = read_config_map(cluster, namespace, CONFIG_MAP).await;
    let keys = keys(&stored, &change);
    write_config_map_keys(cluster, namespace, CONFIG_MAP, &stored, &keys).await?;
    crate::used::tell(&state, zeabur_telemetry::Feature::SignInConfigured);
    Ok(Json(view(cluster, namespace).await))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;
    use zeabur_identity_core::account;

    use super::*;

    fn stored(data: &serde_json::Value) -> Stored {
        Stored {
            object: Some(serde_json::from_value(json!({"data": data})).unwrap()),
            errors: None,
        }
    }

    /// The ConfigMap data after `change` of `data`.
    fn after(data: &[(&str, &str)], change: &SignInChange) -> BTreeMap<String, String> {
        let mut data: BTreeMap<String, String> = data
            .iter()
            .map(|&(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        for (key, value) in keys(&stored(&json!(data)), change) {
            match value {
                Some(value) => data.insert(key.to_owned(), value.to_owned()),
                None => data.remove(key),
            };
        }
        data
    }

    const fn aal3(on: bool) -> SignInChange {
        SignInChange {
            teams: None,
            admin_aal3: Some(on),
        }
    }

    /// Every value, missing or not understood ones included, means here what it means to the
    /// Zeabur Identity release the chart installs.
    #[test]
    fn zeabur_identity_reads_the_settings_the_same_way() {
        assert_eq!(CONFIG_MAP, account::SETTINGS_CONFIG_MAP);
        let values = [
            None,
            Some("any"),
            Some("two-factor"),
            Some("passkey"),
            Some("device-bound-passkey"),
            Some("single"),
            Some("multiple"),
            Some(" passkey\n"),
            Some("yes"),
        ];
        for key in [account::TEAMS_KEY, account::ADMIN_SIGN_IN_KEY, OLD_AAL3_KEY] {
            for value in values {
                let data: BTreeMap<String, String> = value
                    .map(|value| (key.to_owned(), value.to_owned()))
                    .into_iter()
                    .collect();
                let (theirs, _) = account::Settings::from_data(&data);
                let (teams, admin_sign_in) = parse(&stored(&json!(data)));
                let same_teams = match teams {
                    Teams::Single => account::Teams::Single,
                    Teams::Multiple => account::Teams::Multiple,
                };
                let same_sign_in = match admin_sign_in {
                    AdminSignIn::Any => account::AdminSignIn::Any,
                    AdminSignIn::TwoFactor => account::AdminSignIn::TwoFactor,
                    AdminSignIn::Passkey => account::AdminSignIn::Passkey,
                    AdminSignIn::DeviceBoundPasskey => account::AdminSignIn::DeviceBoundPasskey,
                };
                assert_eq!(
                    (theirs.teams, theirs.admin_sign_in),
                    (same_teams, same_sign_in),
                    "{key}: {value:?}"
                );
            }
        }
    }

    #[test]
    fn zeabur_identity_understands_what_a_change_writes() {
        for (on, wanted) in [
            (true, account::AdminSignIn::DeviceBoundPasskey),
            (false, account::AdminSignIn::TwoFactor),
        ] {
            for before in [
                &[][..],
                &[("admin-aal3", "true")],
                &[("admin-sign-in", "device-bound-passkey")],
            ] {
                let data = after(before, &aal3(on));
                assert!(!data.contains_key(OLD_AAL3_KEY), "{data:?}");
                let (settings, bad) = account::Settings::from_data(&data);
                assert_eq!(settings.admin_sign_in, wanted, "{before:?} {on}");
                assert_eq!(bad, Vec::<&str>::new());
            }
        }
    }

    #[test]
    fn a_value_set_by_hand_stays_until_device_bound_passkeys_are_turned_on() {
        for value in ["any", "passkey"] {
            let before = [("admin-sign-in", value)];
            let teams = SignInChange {
                teams: Some(Teams::Multiple),
                admin_aal3: None,
            };
            assert_eq!(after(&before, &teams)["admin-sign-in"], value);
            assert_eq!(after(&before, &aal3(false))["admin-sign-in"], value);
            assert_eq!(
                after(&before, &aal3(true))["admin-sign-in"],
                "device-bound-passkey"
            );
        }
    }

    #[test]
    fn the_older_key_is_reported_and_not_in_effect() {
        let old = stored(&json!({"admin-aal3": "true"}));
        assert_eq!(parse(&old).1, AdminSignIn::TwoFactor);
        assert!(aal3_unread(&old));
        for data in [
            json!({}),
            json!({"admin-aal3": "false"}),
            json!({"admin-aal3": "true", "admin-sign-in": "passkey"}),
        ] {
            assert!(!aal3_unread(&stored(&data)), "{data}");
        }
    }
}
