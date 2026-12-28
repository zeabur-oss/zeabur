import { mkdir, mkdtemp, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"

import type { Page } from "@playwright/test"

import type { ProjectDocument } from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures.ts"
import { deleteService } from "./git.ts"
import { deployForm, invite, member, signInAdmin, toast } from "./members.ts"

// Build with AI: an administrator saves a provider's key for a project, a Developer there uploads
// a folder without a Dockerfile, and the image of the Dockerfile the model wrote runs. With a key
// the provider refuses, the failed build and the settings both say so. The provider is
// web/e2e/manifests/model.yaml, which answers with one fixed Dockerfile.
// scripts/e2e-browser.sh sets ZEABUR_E2E_AI_ADMIN_LINK (an admin account's invitation) only when
// Zeabur Builder, a registry and Keel run here.
const env = (name: string, fallback = "") => process.env[name] ?? fallback
const adminLink = env("ZEABUR_E2E_AI_ADMIN_LINK")
const project = env("ZEABUR_E2E_NAMESPACE")
const zeabur = env("ZEABUR_E2E_URL")
const address = "http://model.model-test.svc"
const key = "stand-in-key"

test.skip(!adminLink, "Zeabur Builder, a registry and Keel are not in this cluster")
test.use({ actionTimeout: 30_000 })

const stamp = Date.now().toString(36)

const settingsRow = (page: Page) => page.getByRole("region", { name: "Write Dockerfiles with AI" })

async function save(page: Page, values: { key: string; address?: string; model?: string }) {
  await page.goto("/cluster/settings")
  await settingsRow(page)
    .getByRole("button", { name: /^(Set up AI$|Edit:)/ })
    .click()
  const form = page.getByRole("dialog")
  await form.getByLabel("API key").fill(values.key)
  if (values.model) await form.getByRole("textbox", { name: "Model" }).fill(values.model)
  await form.getByRole("checkbox", { name: project, exact: true }).check()
  if (values.address) {
    await form.getByRole("button", { name: "Advanced" }).click()
    await form.getByRole("textbox", { name: "API address" }).fill(values.address)
  }
  await form.getByRole("button", { name: "Review changes" }).click()
  await form.getByRole("button", { name: "Save changes" }).click()
  await expect(form).toBeHidden({ timeout: 60_000 })
}

/** Uploads a folder that holds only a page, to build with AI. */
async function upload(page: Page, name: string) {
  const site = join(await mkdtemp(join(tmpdir(), "zeabur-ai-")), name)
  await mkdir(site)
  await writeFile(join(site, "index.html"), `<h1>${name}</h1>\n`)
  await page.goto(`/projects/${project}/create/upload`)
  const form = page.getByRole("main")
  await form.locator("input[type=file][webkitdirectory]").setInputFiles(site)
  await expect(form.getByRole("textbox", { name: "Name" })).toHaveValue(name)
  await form.getByRole("button", { name: "More settings" }).click()
  await form.getByRole("combobox", { name: "Build with" }).click()
  await page.getByRole("option", { name: "Write a Dockerfile with AI" }).click()
  await form.getByRole("textbox", { name: "Port" }).fill("8080")
  await deployForm(page)
  await expect(toast(page, "Uploaded")).toBeVisible({ timeout: 120_000 })
}

async function running(page: Page, name: string) {
  const answer = await page.request.get(`/api/v1/projects/${project}`)
  const { services } = (await answer.json()) as ProjectDocument
  const service = services.find((s) => s.name === name)
  expect(service?.status.word).not.toBe("failed")
  return !!service && service.pods.length > 0 && service.pods.every((p) => p.ready)
}

test("AI writes the Dockerfile of an uploaded folder, and a refused key is named", async ({
  page,
  browser,
}) => {
  test.setTimeout(1_200_000)
  await signInAdmin(page, adminLink)
  const link = await invite(page, "e2e-ai-developer", [{ project, role: "developer" }])
  const developer = await member(browser, link, "e2e-ai-developer", zeabur)
  const deployments = (name: string) =>
    `/projects/${project}/services/Deployment/${name}?tab=deployments`
  const main = developer.getByRole("main")
  const made: string[] = []
  const deploy = async (name: string) => {
    await upload(developer, name)
    made.push(name)
  }
  try {
    await test.step("the image of the Dockerfile AI wrote runs", async () => {
      await save(page, { key, address, model: "claude-sonnet-5-5" })
      await expect(settingsRow(page)).toContainText("1 project can use it")
      const name = `ai-${stamp}`
      await deploy(name)
      await expect
        .poll(() => running(developer, name), { timeout: 600_000, intervals: [5_000] })
        .toBe(true)
      await developer.goto(deployments(name))
      await expect(main).toContainText("Dockerfile written by AI")
    })

    await test.step("a refused key is named on the build and in the settings", async () => {
      await save(page, { key: "another-key" })
      const name = `ai-refused-${stamp}`
      await deploy(name)
      await developer.goto(deployments(name))
      await expect(main).toContainText(`Anthropic refused the key of ${project}`, {
        timeout: 300_000,
      })
      await page.goto("/cluster/settings")
      await expect(settingsRow(page)).toContainText(`Refused the key of ${project}`)
    })
  } finally {
    for (const name of made)
      await test.step(`the Developer deletes ${name} and its Build`, () =>
        deleteService(developer, project, name))
  }
})
