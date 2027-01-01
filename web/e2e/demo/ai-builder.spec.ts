import type { Page } from "@playwright/test"

import type { ClusterSettingApply, AiBuilderSettings } from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures"
import { refusePath } from "./refuse"

const KEY = "placeholder-key"
const group = (page: Page) => page.getByRole("region", { name: "Write Dockerfiles with AI" })
const settings = async (page: Page) =>
  (await (await page.request.get("/api/v1/cluster/ai-builder")).json()) as AiBuilderSettings
const projectsOn = async (page: Page) =>
  (await settings(page)).projects.filter((p) => p.state === "on").map((p) => p.project)

test.describe("without settings", () => {
  test.use({ demoEnv: { ZEABUR_DEMO_AI: "none", ZEABUR_DEMO_BUILD_PLAN_FAILED: "1" } })

  test("the first setup saves the key only in the checked project", async ({ page }) => {
    await page.goto("/cluster/settings")
    await group(page).getByRole("button", { name: "Set up AI" }).click()
    const form = page.getByRole("dialog", { name: "Set up AI" })
    const review = form.getByRole("button", { name: "Review changes" })
    await form.getByRole("textbox", { name: "Model" }).fill("claude-sonnet-5-6")
    await form.getByRole("checkbox", { name: "blog" }).check()
    await expect(review).toBeDisabled()
    await form.getByLabel("API key").fill(KEY)
    await review.click()
    await expect(form).toContainText("blog can use AI.")
    await form.getByText("YAML", { exact: true }).click()
    await expect(form).not.toContainText(KEY)
    await form.getByRole("button", { name: "Save changes" }).click()
    await expect(form).toBeHidden()
    await expect(group(page)).toContainText("claude-sonnet-5-6, 1 project can use it")
    expect(await projectsOn(page)).toEqual(["blog"])
  })

  test("a build Railpack can't plan leads to the setup, then to AI after a confirmation", async ({
    page,
  }) => {
    await page.goto("/projects/blog/services/Deployment/docs?tab=deployments")
    const why = page.getByRole("tabpanel", { name: "Deployments" })
    await expect(why).toContainText("Let blog use AI to write a Dockerfile")
    await why.getByRole("button", { name: "Set up AI" }).click()
    const form = page.getByRole("dialog", { name: "Set up AI" })
    await expect(form.getByRole("checkbox", { name: "blog" })).toBeChecked()
    await form.getByLabel("API key").fill(KEY)
    await form.getByRole("textbox", { name: "Model" }).fill("claude-sonnet-5-6")
    await form.getByRole("button", { name: "Review changes" }).click()
    await form.getByRole("button", { name: "Save changes" }).click()

    await why.getByRole("button", { name: "Write a Dockerfile with AI" }).click()
    const ask = page.getByRole("dialog", { name: "Let AI write the Dockerfile for docs" })
    await expect(ask).toContainText("Anthropic reads the code of docs")
    await ask.getByRole("button", { name: "Build with AI" }).click()
    await expect(ask).toBeHidden()
    await expect(page.getByRole("tabpanel")).toContainText("Dockerfile written by AI")
  })
})

test.describe("opened from a service's source", () => {
  test.use({ demoEnv: { ZEABUR_DEMO_AI: "none", ZEABUR_DEMO_KEEL: "1" } })

  test("Enter in the settings doesn't send the form behind them", async ({ page }) => {
    await page.goto("/projects/blog/services/Deployment/web?tab=settings")
    await page.getByRole("button", { name: "Upload a folder" }).click()
    const source = page.getByRole("dialog", { name: "Upload a folder" })
    await source.getByRole("combobox", { name: "Build with" }).click()
    await page.getByRole("option", { name: "Write a Dockerfile with AI" }).click()
    await source.getByRole("button", { name: "Set up AI" }).click()
    const form = page.getByRole("dialog", { name: "Set up AI" })
    await form.getByLabel("API key").fill(KEY)
    await form.getByRole("textbox", { name: "Model" }).fill("claude-sonnet-5-6")
    await form.getByRole("textbox", { name: "Model" }).press("Enter")
    await form.getByRole("button", { name: "Save changes" }).click()
    await expect(form).toBeHidden()
    await expect(source).toContainText("The code goes to")
    await expect(source).not.toContainText("Choose an archive")
  })
})

test("a save that stops says what was written, and saving again finishes it", async ({ page }) => {
  const path = "**/api/v1/cluster/settings/apply"
  await page.route(path, async (route) => {
    const { setting, writes } = route.request().postDataJSON() as ClusterSettingApply
    expect(setting).toEqual({ type: "aiBuilder" })
    expect(JSON.stringify(writes)).not.toContain(KEY)
    const [first, second] = writes
    const applied = await route.fetch({ postData: { setting, writes: [first] } })
    expect(applied.ok()).toBe(true)
    await route.fulfill({
      status: 403,
      contentType: "application/problem+json",
      json: {
        type: "/problems/forbidden",
        title: "The cluster does not allow this",
        status: 403,
        kind: "forbidden",
        detail: "The cluster refused the write.",
        fix: "",
        summary: { key: "problem.summary.forbidden", params: {} },
        denied: { verb: "create", group: "", resource: "secrets", namespace: "shop" },
        applied: [{ ...first.target, verb: "patch" }],
        failed: { step: 1, dryRun: false, object: { ...second.target, verb: "create" } },
      },
    })
  })
  await page.goto("/cluster/settings")
  await group(page).getByRole("button", { name: "Edit: Anthropic" }).click()
  const form = page.getByRole("dialog", { name: "Edit AI settings" })
  await form.getByRole("checkbox", { name: "shop" }).check()
  await expect(form).toContainText("Enter it again to add shop")
  await form.getByLabel("API key").fill(KEY)
  await form.getByRole("button", { name: "Review changes" }).click()
  await form.getByRole("button", { name: "Save changes" }).click()

  const done = form.getByRole("region", { name: "What was done" })
  await expect(done).toContainText(/blog\/zeabur-ai-builder-\w+\s*Changed/)
  await expect(done).toContainText(/shop\/zeabur-ai-builder-\w+\s*Not created/)
  await expect(form.getByLabel("API key")).toHaveValue(KEY)

  await page.unroute(path)
  await form.getByRole("button", { name: "Review changes" }).click()
  await form.getByRole("button", { name: "Save changes" }).click()
  await expect(form).toBeHidden()
  expect(await projectsOn(page)).toEqual(["blog", "shop"])
})

test("another provider needs a key of its own, and unchecking turns a project off", async ({
  page,
}) => {
  await page.goto("/cluster/settings")
  await group(page).getByRole("button", { name: "Edit: Anthropic" }).click()
  const form = page.getByRole("dialog", { name: "Edit AI settings" })
  await form.getByRole("combobox", { name: "Provider" }).click()
  await page.getByRole("option", { name: "OpenAI", exact: true }).click()
  await form.getByRole("textbox", { name: "Model" }).fill("gpt-6")
  const review = form.getByRole("button", { name: "Review changes" })
  await expect(review).toBeDisabled()
  await form.getByLabel("API key").fill(KEY)
  await review.click()
  await form.getByRole("button", { name: "Save changes" }).click()
  await expect(form).toBeHidden()
  await expect(group(page)).toContainText("gpt-6, 1 project can use it")
  expect(await projectsOn(page)).toEqual(["blog"])

  await group(page).getByRole("button", { name: "Edit: OpenAI" }).click()
  await form.getByRole("checkbox", { name: "blog" }).uncheck()
  await review.click()
  await form.getByRole("button", { name: "Save changes" }).click()
  await expect(form).toBeHidden()
  expect(await projectsOn(page)).toEqual([])
})

test.describe("with a service built with AI", () => {
  test.use({ demoEnv: { ZEABUR_DEMO_BUILD_AGENT: "1" } })

  test("removal names the services that can't be updated, then deletes the settings", async ({
    page,
  }) => {
    await page.goto("/cluster/settings")
    await group(page).getByRole("button", { name: "More" }).click()
    await page.getByRole("menuitem", { name: "Remove AI settings" }).click()
    const dialog = page.getByRole("dialog", { name: "Remove AI settings" })
    await expect(dialog.getByRole("region", { name: "Affected" })).toContainText("docs")
    await dialog.getByRole("button", { name: "Remove AI settings" }).click()
    await expect(dialog).toBeHidden()
    await expect(group(page)).toContainText("AI isn't set up yet")
    expect((await settings(page)).exists).toBe(false)
  })
})

test.describe("with a refused key", () => {
  test.use({ demoEnv: { ZEABUR_DEMO_BUILD_AGENT: "refused" } })

  test("the failed build leads to another key", async ({ page }) => {
    await page.goto("/projects/blog/services/Deployment/docs?tab=deployments")
    const panel = page.getByRole("tabpanel", { name: "Deployments" })
    await expect(panel).toContainText("Anthropic refused the key of blog")
    await expect(panel).not.toContainText("Dockerfile and analysis")
    await panel.getByRole("button", { name: "Replace the key" }).click()
    const form = page.getByRole("dialog", { name: "Replace the key" })
    await form.getByLabel("API key").fill(KEY)
    await form.getByRole("button", { name: "Review changes" }).click()
    await expect(form).toContainText("New key for blog.")
    await form.getByRole("button", { name: "Save changes" }).click()
    await expect(form).toBeHidden()
  })
})

test.describe("with a model the provider doesn't have", () => {
  test.use({ demoEnv: { ZEABUR_DEMO_BUILD_AGENT: "unknown-model" } })

  test("the failed build and the settings lead to another model", async ({ page }) => {
    await page.goto("/projects/blog/services/Deployment/docs?tab=deployments")
    const panel = page.getByRole("tabpanel", { name: "Deployments" })
    await expect(panel).toContainText("Anthropic doesn't have the model in the AI settings")
    await expect(panel.getByRole("button", { name: "Change the model" })).toBeVisible()

    await page.goto("/cluster/settings")
    await expect(group(page)).toContainText("Has no model named claude-sonnet-5-6.")
    await group(page)
      .getByRole("button", { name: /^Change the model/ })
      .click()
    const form = page.getByRole("dialog")
    await expect(form).toContainText("Anthropic has no model named claude-sonnet-5-6.")
    await form.getByRole("textbox", { name: "Model" }).fill("claude-opus-5-6")
    await expect(form).not.toContainText("has no model named")
    await form.getByRole("button", { name: "Review changes" }).click()
    await form.getByRole("button", { name: "Save changes" }).click()
    await expect(form).toBeHidden()
    await expect(group(page)).toContainText("claude-opus-5-6, ")

    await page.goto("/projects/blog/services/Deployment/docs?tab=deployments")
    await expect(panel).toContainText("The model has been changed since. Build again.")
  })
})

for (const { how, reason, detail } of [
  {
    how: "unreachable",
    reason: "The request to the AI provider failed, so AI couldn't write a Dockerfile.",
    detail: "client error (Connect)",
  },
  {
    how: "unbuildable",
    reason: "AI wrote a Dockerfile, but the image still didn't build after several tries.",
    detail: "COPY no-such-file /",
  },
  {
    how: "unfinished",
    reason: "AI ran out of time or tokens before the Dockerfile was ready.",
    detail: "ran for 1200 s",
  },
])
  test.describe(`with an ${how} plan`, () => {
    test.use({ demoEnv: { ZEABUR_DEMO_BUILD_AGENT: how } })

    test("the failed build gives the reason, and doesn't say the project has no app", async ({
      page,
    }) => {
      await page.goto("/projects/blog/services/Deployment/docs?tab=deployments")
      const panel = page.getByRole("tabpanel", { name: "Deployments" })
      await expect(panel).toContainText(reason)
      await expect(panel).toContainText(detail)
      await expect(panel).not.toContainText("Found no app to build")
      await expect(panel).not.toContainText("Couldn't tell how to build this project")
    })
  })

test.describe("a developer of blog", () => {
  test.use({
    demoEnv: { ZEABUR_DEMO_KEEL: "1", ZEABUR_DEMO_AI: "none", ZEABUR_DEMO_MEMBER: "blog" },
  })

  test("reads whom to ask, and can't deploy with AI until then", async ({ page }) => {
    await page.goto("/projects/blog/create/git")
    await page.getByRole("button", { name: "More settings" }).click()
    await page.getByRole("combobox", { name: "Build with" }).click()
    await page.getByRole("option", { name: "Write a Dockerfile with AI" }).click()
    const main = page.getByRole("main")
    await expect(main).toContainText("blog can't use AI yet. An administrator can turn it on.")
    await expect(main.getByRole("button", { name: "Set up AI" })).toHaveCount(0)
    await expect(main.getByRole("button", { name: "Deploy", exact: true })).toBeDisabled()
    // Closed, the settings no longer say why.
    await page.getByRole("button", { name: "More settings" }).click()
    await expect(main.getByText("blog can't use AI yet.").filter({ visible: true })).toHaveCount(1)
  })
})

test("a sign-in from YAML says how to change the provider", async ({ page }) => {
  await page.route("**/api/v1/cluster/ai-builder", async (route) => {
    const response = await route.fetch()
    const json = (await response.json()) as AiBuilderSettings
    if (json.agent) json.agent.credential = { type: "serviceAccount", name: "builder" }
    await route.fulfill({ response, json })
  })
  await page.goto("/cluster/settings")
  await group(page).getByRole("button", { name: "Edit" }).click()
  const form = page.getByRole("dialog", { name: "Edit AI settings" })
  await expect(form.getByRole("combobox", { name: "Provider" })).toBeDisabled()
  await expect(form).toContainText("Choose “Use an API key” to change it.")
  await form.getByRole("button", { name: "Use an API key" }).click()
  await expect(form.getByRole("combobox", { name: "Provider" })).toBeEnabled()
})

test("keys that a removal left can still be deleted", async ({ page }) => {
  await page.route("**/api/v1/cluster/ai-builder", async (route) => {
    const response = await route.fetch()
    const json = (await response.json()) as AiBuilderSettings
    await route.fulfill({
      response,
      json: { ...json, exists: false, agent: null, keysLeft: ["blog"] },
    })
  })
  await page.goto("/cluster/settings")
  await expect(group(page)).toContainText("The previous API key is still in blog")
  await group(page).getByRole("button", { name: "More" }).click()
  await page.getByRole("menuitem", { name: "Remove AI settings" }).click()
  const dialog = page.getByRole("dialog", { name: "Remove AI settings" })
  await expect(dialog.getByRole("region", { name: "Deleted" })).toHaveText(/The keys in blog$/)
  await expect(dialog.getByRole("button", { name: "Remove AI settings" })).toBeEnabled()
})

test("who can't read the settings is told whom to ask", async ({ page }) => {
  await refusePath(page, "cluster/ai-builder")
  await page.goto("/cluster/settings")
  await expect(group(page)).toContainText("You don't have permission to view this setting.")
  await expect(group(page).getByRole("button")).toHaveCount(0)
})
