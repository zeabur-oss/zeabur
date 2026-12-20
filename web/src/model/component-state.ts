import type { Schemas } from "@/api/client"
import { buttonOf } from "@/model/component-button"

/** What an installed component needs from a person: its incident says it is down, Zeabur has
 * steps to write again or a HelmChart to move to the component's Job, or the catalog tests a
 * newer version than Zeabur installed. */
export type Need = "down" | "apply" | "update"

const behind = new Set(["behind-major", "behind-minor", "behind-patch"])

/** The update Zeabur's plan writes: only for a component Zeabur installed, to the version the
 * catalog tested. */
export const updateOf = (installation: Schemas.Installation) =>
  installation.source === "zeabur" && installation.tested && behind.has(installation.upgrade ?? "")
    ? installation.tested
    : undefined

export function needOf(
  installation: Schemas.Installation | undefined,
  down: boolean,
): Need | undefined {
  if (!installation) return undefined
  if (down) return "down"
  if (buttonOf(installation) !== "manage") return undefined
  if (installation.unstarted?.length || installation.outdated || installation.helmCharts?.length)
    return "apply"
  return updateOf(installation) ? "update" : undefined
}

const order: (Need | undefined)[] = ["down", "apply", "update"]

/** Failing cards first, then the ones with something to apply, then updates. */
export const rankOf = (need: Need | undefined) => (need ? order.indexOf(need) : order.length)
