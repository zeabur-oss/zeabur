import type { Page } from "@playwright/test"

/** The name of a server terminal's pod comes from the time, and the demo's clock stands still: gives
 * each terminal a name of its own, so a second one on the same server does not meet the first. */
export async function ownNodeShells(page: Page) {
  await page.route("**/api/v1/cluster/node-shells/plan", async (route) => {
    const response = await route.fetch()
    const { pod } = await response.json()
    const own = `${pod.slice(0, -6)}${crypto.randomUUID().slice(0, 6)}`
    await route.fulfill({ response, body: (await response.text()).replaceAll(pod, own) })
  })
}
