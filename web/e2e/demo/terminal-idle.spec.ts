import type { ServerFrame } from "../../src/api/zeabur.ts"
import { expect, openTerminalFromLogs, test } from "../fixtures.ts"

test("a terminal closed for being idle keeps its tab and reopens", async ({ page }) => {
  const dock = page.getByRole("region", { name: "Terminal" })
  let opened = 0
  await page.routeWebSocket(/\/exec/, (socket) => {
    opened += 1
    socket.send(JSON.stringify({ type: "ready", container: "talker" } satisfies ServerFrame))
    socket.send(Buffer.from("$ "))
    if (opened === 1) setTimeout(() => socket.close({ code: 4001, reason: "idle" }), 400)
  })
  await page.goto("/projects/lab/services/Deployment/talker?tab=logs")
  await openTerminalFromLogs(page)
  const panel = dock.getByRole("tabpanel")
  await expect(panel.getByText("Closed after 15 minutes without input or output.")).toBeVisible()
  await expect(dock).toBeVisible()
  await expect(dock.getByRole("tab", { name: "talker" })).toBeVisible()
  await panel.getByRole("button", { name: "Reopen" }).click()
  await expect(dock.getByText("Connected", { exact: true })).toBeVisible()
})
