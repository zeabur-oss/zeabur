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

/// How many teams share the cluster.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
#[derive(strum::IntoStaticStr, strum::VariantArray)]
#[strum(serialize_all = "kebab-case")]
pub enum Teams {
    /// One team. An idle admin session ends after an hour.
    Single,
    /// Several teams. An idle admin session ends after 15 minutes.
    Multiple,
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
    /// The ConfigMap the settings are kept in.
    pub stored_in: ObjectReference,
    /// Whether the person may change them, as far as their RBAC rules in that namespace tell.
    pub can_change: AccessReview,
    /// Whether the person is an admin account with a device-bound passkey, which
    /// `device-bound-passkey` needs.
    pub device_bound_passkey: bool,
    /// The ConfigMap, when it could not be read.
    pub errors: Vec<Status>,
}

/// The ways to sign in that Zeabur sets. The others are set by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
#[derive(strum::IntoStaticStr, strum::VariantArray)]
#[strum(serialize_all = "kebab-case")]
pub enum AdminSignInChoice {
    /// A passkey, a password with a code, or a provider that asks for a second factor.
    TwoFactor,
    /// Only a passkey that is not synced to other devices.
    DeviceBoundPasskey,
}

/// A change of how admin accounts sign in. A field left out stays as it is.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignInChange {
    /// How many teams share the cluster.
    #[serde(default)]
    pub teams: Option<Teams>,
    /// The ways an admin account may sign in.
    #[serde(default)]
    pub admin_sign_in: Option<AdminSignInChoice>,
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

/// The keys `change` sets.
fn keys(change: &SignInChange) -> Vec<(&'static str, Option<&'static str>)> {
    let teams = change.teams.map(|teams| (TEAMS_KEY, Some(teams.into())));
    let sign_in = change
        .admin_sign_in
        .map(|choice| (ADMIN_SIGN_IN_KEY, Some(choice.into())));
    teams.into_iter().chain(sign_in).collect()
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
/// `zeabur-identity-settings` in Zeabur Identity's namespace. `device-bound-passkey` is refused
/// unless you are an admin account with one.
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
    if change.admin_sign_in == Some(AdminSignInChoice::DeviceBoundPasskey) {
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
    let keys = keys(&change);
    write_config_map_keys(cluster, namespace, CONFIG_MAP, &stored, &keys).await?;
    crate::used::tell(&state, zeabur_telemetry::Feature::SignInConfigured);
    Ok(Json(view(cluster, namespace).await))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;
    use strum::VariantArray as _;
    use zeabur_identity_core::account;
    use zeabur_test_support::names::assert_serde_names;

    use super::*;

    #[test]
    fn derived_names_are_the_ones_serde_writes() {
        assert_serde_names(|teams: Teams| <&str>::from(teams));
        for choice in AdminSignInChoice::VARIANTS {
            let read: AdminSignInChoice =
                serde_json::from_value(json!(<&str>::from(choice))).unwrap();
            assert_eq!(read, *choice);
        }
    }

    fn stored(data: &serde_json::Value) -> Stored {
        Stored {
            object: Some(serde_json::from_value(json!({"data": data})).unwrap()),
            errors: None,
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
        for key in [account::TEAMS_KEY, account::ADMIN_SIGN_IN_KEY] {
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
        for (choice, wanted) in [
            (
                AdminSignInChoice::DeviceBoundPasskey,
                account::AdminSignIn::DeviceBoundPasskey,
            ),
            (
                AdminSignInChoice::TwoFactor,
                account::AdminSignIn::TwoFactor,
            ),
        ] {
            let change = SignInChange {
                teams: Some(Teams::Multiple),
                admin_sign_in: Some(choice),
            };
            let data = keys(&change)
                .into_iter()
                .filter_map(|(key, value)| Some((key.to_owned(), value?.to_owned())))
                .collect();
            let (settings, bad) = account::Settings::from_data(&data);
            assert_eq!(
                (settings.teams, settings.admin_sign_in),
                (account::Teams::Multiple, wanted)
            );
            assert_eq!(bad, Vec::<&str>::new());
        }
    }

    #[test]
    fn a_change_of_the_idle_time_leaves_the_way_to_sign_in() {
        let change = SignInChange {
            teams: Some(Teams::Multiple),
            admin_sign_in: None,
        };
        assert_eq!(keys(&change), [("teams", Some("multiple"))]);
    }
}
