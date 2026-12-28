import type { Response } from "@playwright/test"

import type { ComponentApplied, ComponentPlan, ComponentStepRequest } from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures"

test("an install writes a step once, and then only reads what it waits for", async ({ page }) => {
  await page.clock.install()
  await page.goto("/cluster/components")
  await page.getByRole("button", { name: "KEDA", exact: true }).click()
  const drawer = page.getByRole("dialog", { name: "KEDA", exact: true })
  const path = "/api/v1/cluster/components/keda"
  const writes: string[] = []
  page.on("request", (request) => {
    if (request.url().endsWith(path + "/apply"))
      writes.push((request.postDataJSON() as ComponentStepRequest).step.id)
  })
  const applied = page.waitForResponse("**" + path + "/apply")
  await drawer.getByRole("button", { name: "Install", exact: true }).click()
  const { plan, written } = (await (await applied).json()) as ComponentApplied
  expect(written).toContainEqual(expect.objectContaining({ kind: "HelmChart", name: "keda" }))
  const step = plan.steps[0]
  expect(step).toMatchObject({ state: "waiting", waitsFor: { kind: "HelmChart" } })
  await expect(drawer.getByText("Waiting for KEDA to be ready").first()).toBeVisible()
  await expect(drawer.getByText(/kube-system\/keda/)).toBeHidden()
  await drawer.getByRole("button", { name: "Details", exact: true }).click()
  await expect(drawer.getByText(/kube-system\/keda/).first()).toBeVisible()

  // No helm-controller runs in the demo. Each poll must find the same pending chart.
  const polls: Response[] = []
  page.on("response", (response) => {
    if (response.url().endsWith(path + "/plan")) polls.push(response)
  })
  for (const index of [0, 1]) {
    await expect
      .poll(async () => {
        await page.clock.fastForward(3_000)
        return polls[index]
      })
      .toBeDefined()
    const current = (await polls[index].json()) as ComponentPlan
    expect(current.steps[0]).toMatchObject({
      id: step.id,
      state: "waiting",
      waitsFor: step.waitsFor,
    })
    expect(current.next).toBeUndefined()
  }
  expect(writes).toEqual([step.id])
})
