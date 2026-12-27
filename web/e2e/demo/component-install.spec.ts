import { expect, test } from "../fixtures"

test("an install writes a step once, and then only reads what it waits for", async ({ page }) => {
  const sent = { plan: 0, apply: 0 }
  page.on("request", (request) => {
    const asked = /\/cluster\/components\/keda\/(plan|apply)$/.exec(request.url())?.[1]
    if (asked === "plan" || asked === "apply") sent[asked] += 1
  })
  await page.goto("/cluster/components")
  await page.getByRole("button", { name: "KEDA", exact: true }).click()
  const drawer = page.getByRole("dialog", { name: "KEDA", exact: true })
  await drawer.getByRole("button", { name: "Install", exact: true }).click()

  // The demo has no helm-controller, so the chart stays as it was written.
  await expect(drawer.getByText("Waiting for KEDA to be ready").first()).toBeVisible()
  await expect(drawer.getByText(/kube-system\/keda/)).toBeHidden()
  await drawer.getByRole("button", { name: "Details", exact: true }).click()
  await expect(drawer.getByText(/kube-system\/keda/).first()).toBeVisible()
  const reviewed = sent.plan
  await expect.poll(() => sent.plan, { timeout: 15_000 }).toBeGreaterThan(reviewed + 1)
  expect(sent.apply).toBe(1)

  // Another visit sees the same progress, from the cluster.
  const plan = await page.request.post("/api/v1/cluster/components/keda/plan", {
    data: { action: "install" },
  })
  const { steps, next } = await plan.json()
  expect(steps[0]).toMatchObject({ state: "waiting", waitsFor: { kind: "HelmChart" } })
  expect(next).toBeUndefined()
})
