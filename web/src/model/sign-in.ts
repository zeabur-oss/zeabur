import type { Schemas } from "@/api/client"

/** The change to how administrators sign in, from what the person `chose`. What they did not touch
 * stays as the cluster has it, also when somebody else changed it while the form was open. */
export function signInChange(
  setting: Schemas.SignInSetting,
  chose: Schemas.SignInChange,
): Schemas.SignInChange {
  const { teams, adminSignIn } = chose
  const change: Schemas.SignInChange = {}
  if (teams && teams !== setting.teams) change.teams = teams
  // Off again after on: a way to sign in that was set by hand stays.
  const keys = adminSignIn === "device-bound-passkey"
  if (adminSignIn && keys !== (setting.adminSignIn === "device-bound-passkey"))
    change.adminSignIn = adminSignIn
  return change
}
