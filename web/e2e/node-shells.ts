import type { Page } from "@playwright/test"

import type { Schemas } from "../src/api/client"

/** The name of a server terminal's pod comes from the time, and the demo's clock stands still: gives
 * each terminal a name of its own, so a second one on the same server does not meet the first. */
export async function ownNodeShells(
  page: Page,
  change: (plan: Schemas.NodeShellPlan) => Schemas.NodeShellPlan = (plan) => plan,
) {
  await page.route("**/api/v1/cluster/node-shells/plan", async (route) => {
    const response = await route.fetch()
    const { pod } = await response.json()
    const own = `${pod.slice(0, -6)}${crypto.randomUUID().slice(0, 6)}`
    const plan = JSON.parse((await response.text()).replaceAll(pod, own))
    await route.fulfill({ response, json: change(plan) })
  })
}
