import type { Schemas } from "@/api/client"

/** The change to how administrators sign in, from what the person `chose`. What they did not touch
 * stays as the cluster has it, also when somebody else changed it while the form was open. */
export function signInChange(
  setting: Schemas.SignInSetting,
  chose: Schemas.SignInChange,
): Schemas.SignInChange {
  const { teams, adminAal3 } = chose
  const change: Schemas.SignInChange = {}
  if (teams && teams !== setting.teams) change.teams = teams
  if (adminAal3 != null && (adminAal3 !== setting.adminAal3 || setting.adminAal3Unread))
    change.adminAal3 = adminAal3
  // Saved as it is: security keys stay off, and the older choice goes.
  if (setting.adminAal3Unread && !change.teams) change.adminAal3 ??= false
  return change
}
