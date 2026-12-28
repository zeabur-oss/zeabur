import type { APIRequestContext, Page } from "@playwright/test"
import { parse } from "yaml"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

const settingsOf = (page: Page) => page.locator("#compute")

/** The cluster has no component that changes the number by time. */
const missing = (page: Page) =>
  page.route("**/projects/payments/scaling", async (route) => {
    const response = await route.fetch()
    const body = (await response.json()) as Schemas.ProjectScaling
    const error = { code: 404, reason: "NotFound", message: "not found" }
    await route.fulfill({ response, json: { ...body, items: [], error } })
  })

test("the number of replicas is one field, and the hours are under it", async ({ page }) => {
  await page.goto("/projects/payments/services/Deployment/webhooks?tab=settings")
  const settings = settingsOf(page)
  const replicas = settings.getByRole("textbox", { name: "Replicas" })
  await expect(replicas).toHaveValue("2")
  await expect(settings).toContainText("Monday to Friday, 09:00 to 18:00")
  await expect(settings).toContainText("Up to 8 replicas when rabbitmq asks for more")

  await replicas.fill("0")
  await expect(settings).toContainText("The service stops outside the hours below")
  await replicas.fill("3")

  await settings.getByRole("button", { name: "Edit By time of day" }).click()
  const drawer = page.getByRole("dialog")
  await expect(drawer).toContainText("3 replicas run at other times")
  await drawer.getByLabel("End", { exact: true }).fill("02:00")
  await expect(drawer.getByLabel("End (next day)")).toHaveValue("02:00")
  await drawer.getByLabel("Maximum replicas").fill("3")
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  await expect(drawer).toContainText("Enter a whole number from 4 to 1000.")
  await drawer.getByLabel("Maximum replicas").fill("10")
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  await expect(settings).toContainText("Up to 10 replicas")
  await expect(settings).toContainText("09:00 to 02:00 the next day")
})

test("hours that overlap say how many replicas run", async ({ page }) => {
  await page.goto("/projects/payments/services/Deployment/webhooks?tab=settings")
  await settingsOf(page).getByRole("button", { name: "Edit By time of day" }).click()
  const drawer = page.getByRole("dialog")
  await drawer.getByRole("button", { name: "Add hours" }).click()
  await drawer.getByLabel("Replicas", { exact: true }).last().fill("6")
  await expect(drawer).toContainText("These hours overlap others, so up to 6 replicas run.")
})

test("a service gets its first hours, in a time zone from the list", async ({ page }) => {
  await page.goto("/projects/payments/services/Deployment/api?tab=settings")
  const settings = settingsOf(page)
  await settings.getByRole("button", { name: "Add hours" }).click()
  const drawer = page.getByRole("dialog")
  const zone = drawer.getByRole("combobox", { name: "Time zone" })
  await zone.fill("Lisbon")
  await page.getByRole("option", { name: "Europe/Lisbon" }).click()
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  await expect(settings).toContainText("(Europe/Lisbon), 4 replicas")
  await page
    .locator("[data-slot=draft-bar]")
    .getByRole("button", { name: "Details", exact: true })
    .click()
  const plan = page.getByRole("dialog")
  await expect(plan).toContainText("3 replicas run at other times")
  await plan.getByRole("button", { name: "Create", exact: true }).click()
  await expect(settings).toContainText("Not in effect yet")
})

test("a missing component is installed along with the first hours", async ({ page }) => {
  await missing(page)
  await page.goto("/projects/payments/services/Deployment/api?tab=settings")
  const settings = settingsOf(page)
  await settings.getByRole("button", { name: "Add hours" }).click()
  const drawer = page.getByRole("dialog")
  await expect(drawer).toContainText("KEDA is installed as well.")
  const plan = page.waitForRequest((r) => /components\/keda\/plan/.test(r.url()))
  await drawer.getByRole("button", { name: "Install and add" }).click()
  await plan
  await expect(settings).toContainText("Monday to Friday, 09:00 to 18:00")
})

test("a service that is stopped outside its hours says so", async ({ page }) => {
  await page.goto("/projects/analytics/services/Deployment/rollup-daily")
  await expect(
    page.getByText("0 for now. The service starts during its scheduled hours"),
  ).toBeVisible()
  await page.goto("/projects/analytics/services/Deployment/rollup-daily?tab=settings")
  const settings = settingsOf(page)
  await settings.getByRole("button", { name: "Edit By time of day" }).click()
  await page.getByRole("button", { name: /^Remove Every day/ }).click()
  await page.getByRole("dialog").getByRole("button", { name: "Add to changes" }).click()
  await expect(settings).toContainText("The replica count above then applies at all times")
})

const RULE = "/api/v1/projects/payments/objects/keda.sh/v1alpha1/scaledobjects/webhooks"

/** The spec of the rule, as the cluster has it now. */
async function specOf(request: APIRequestContext) {
  const response = await request.get(RULE)
  expect(response.ok()).toBe(true)
  const { yaml } = (await response.json()) as Schemas.ObjectDocument
  return (parse(yaml) as { spec: Record<string, unknown> }).spec
}

/** A change of the rule that another admin makes while the page is open. */
async function changeRule(request: APIRequestContext, spec: Record<string, unknown>) {
  const project = "/api/v1/projects/payments"
  const changes: Schemas.Change[] = [
    {
      op: "edit",
      resource: { group: "keda.sh", version: "v1alpha1", resource: "scaledobjects" },
      name: "webhooks",
      specOnly: true,
      yaml: JSON.stringify({ spec }),
    },
  ]
  const planned = await request.post(`${project}/plan`, { data: { changes } })
  expect(planned.ok()).toBe(true)
  const { objects } = (await planned.json()) as Schemas.PlanResponse
  const writes = objects.map(({ target, write }) => ({ target, write }))
  const applied = await request.post(`${project}/apply`, { data: { changes, writes } })
  expect(applied.ok()).toBe(true)
}

async function refresh(page: Page) {
  await page.getByRole("button", { name: "More", exact: true }).click()
  await page.getByRole("menuitem", { name: "Refresh" }).click()
  await page.keyboard.press("Escape")
}

test("an edit leaves what another admin changed in the meantime", async ({ page }) => {
  await page.goto("/projects/payments/services/Deployment/webhooks?tab=settings")
  const settings = settingsOf(page)
  await settings.getByRole("button", { name: "Edit By time of day" }).click()
  const drawer = page.getByRole("dialog")
  await drawer.getByLabel("Maximum replicas").fill("10")
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  await expect(settings).toContainText("Up to 10 replicas")
  await settings.getByRole("textbox", { name: "Maximum memory" }).fill("512Mi")

  const [hours] = (await specOf(page.request)).triggers as Schemas.ScaleTrigger[]
  const later = { ...hours, metadata: { ...hours?.metadata, end: "0 20 * * 1-5" } }
  await changeRule(page.request, {
    minReplicaCount: 1,
    pollingInterval: 15,
    fallback: { failureThreshold: 3, replicas: 2 },
    triggers: [later, { type: "cpu", metricType: "Utilization", metadata: { value: "70" } }],
  })
  const before = await specOf(page.request)
  await refresh(page)
  await expect(settings.getByRole("textbox", { name: "Replicas" })).toHaveValue("1")

  await page
    .locator("[data-slot=draft-bar]")
    .getByRole("button", { name: "Details", exact: true })
    .click()
  await page.getByRole("dialog").getByRole("button", { name: "Apply 2 changes" }).click()
  await expect
    .poll(async () => await specOf(page.request))
    .toEqual({ ...before, maxReplicaCount: 10 })
})

test("the number of replicas follows the cluster again after an apply", async ({ page }) => {
  await page.goto("/projects/payments/services/Deployment/webhooks?tab=settings")
  const replicas = settingsOf(page).getByRole("textbox", { name: "Replicas" })
  await replicas.fill("3")
  await page
    .locator("[data-slot=draft-bar]")
    .getByRole("button", { name: "Details", exact: true })
    .click()
  await page.getByRole("dialog").getByRole("button", { name: "Save YAML" }).click()
  await expect.poll(async () => await specOf(page.request)).toMatchObject({ minReplicaCount: 3 })
  await changeRule(page.request, { minReplicaCount: 4 })
  await refresh(page)
  await expect(replicas).toHaveValue("4")
})
