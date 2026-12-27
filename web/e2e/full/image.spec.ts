import type { Page } from "@playwright/test"

import type { ProjectList } from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures.ts"
import { deleteService } from "./git.ts"
import { deployForm, invite, member, openToInternet, planAndApply, signInAdmin } from "./members.ts"

// Deploy an image, then delete it: the delete plan offers what only the service uses (its
// Kubernetes Service, `-env` Secret, Ingress and volume claim, which is chosen here) and, once
// applied, none of them is left. In a
// project Zeabur creates (Pod Security baseline), a root image runs as Compatible and an image
// with a numeric user is Strict, both chosen for the Developer. The admin then deletes that project,
// so removing Zeabur leaves the cluster as it was.
// scripts/e2e-browser.sh sets, besides ZEABUR_E2E_URL and ZEABUR_E2E_NAMESPACE:
//
//   ZEABUR_E2E_IMAGE_ADMIN_LINK  an invitation for `e2e-image-admin`, an admin account
//                               (`invite --admin`)
//   ZEABUR_E2E_IMAGE             the image, by default traefik/whoami:v1.10.3 (port 80)
const env = (name: string, fallback = "") => process.env[name] ?? fallback
const adminLink = env("ZEABUR_E2E_IMAGE_ADMIN_LINK")
const project = env("ZEABUR_E2E_NAMESPACE")
const zeabur = env("ZEABUR_E2E_URL")
const image = env("ZEABUR_E2E_IMAGE", "traefik/whoami:v1.10.3")

test.skip(!adminLink, "no invitation for e2e-image-admin")
test.use({ actionTimeout: 30_000 })

const name = `img-${Date.now().toString(36)}`
const baselineProject = `psa-${Date.now().toString(36)}`

const isReady = (page: Page, inProject: string, service: string) =>
  expect
    .poll(
      async () => {
        const list = (await (await page.request.get("/api/v1/projects")).json()) as ProjectList
        const workloads = list.items.find((p) => p.name === inProject)?.workloads
        if (!workloads || "error" in workloads) return undefined
        return workloads.services.find((s) => s.name === service)?.ready
      },
      { timeout: 180_000 },
    )
    .toBe(1)

test("a Developer deploys an image and deletes it with what it made", async ({ page, browser }) => {
  test.setTimeout(600_000)
  let developerLink = ""
  await test.step("the admin invites a Developer", async () => {
    await signInAdmin(page, adminLink)
    const created = await planAndApply(page, baselineProject, [
      { op: "createProject", displayName: null },
    ])
    expect(created.status, JSON.stringify(created)).toBe(200)
    developerLink = await invite(page, "e2e-image-developer", [
      { project, role: "developer" },
      { project: baselineProject, role: "developer" },
    ])
  })
  const developer = await member(browser, developerLink, "e2e-image-developer", zeabur)
  let made = false
  try {
    await test.step("the Developer deploys an image with a port, a domain, a variable and a volume", async () => {
      await developer.goto(`/projects/${encodeURIComponent(project)}`)
      await developer.getByRole("main").getByRole("link", { name: "Create service" }).click()
      await developer.getByRole("button", { name: /^Docker image/ }).click()
      const form = developer.getByRole("main")
      await form.getByRole("textbox", { name: "Image" }).fill(image)
      await form.getByRole("textbox", { name: "Name", exact: true }).fill(name)
      await form.getByRole("button", { name: "More settings" }).click()
      await form.getByRole("textbox", { name: "Port" }).fill("80")
      await form.getByRole("textbox", { name: "Variables" }).fill("GREETING=hello")
      await form.getByRole("switch", { name: "Disk" }).click()
      await openToInternet(form, `${name}.example.test`)
      await deployForm(developer)
      await expect(developer).toHaveURL(new RegExp(`/services/Deployment/${name}`), {
        timeout: 30_000,
      })
      made = true
    })
    for (const [service, image, port, profile] of [
      ["root", "nginx:latest", "80", "Compatible"],
      ["unprivileged", "nginxinc/nginx-unprivileged:latest", "8080", "Strict"],
    ]) {
      await test.step(`the Developer deploys ${image}, which Zeabur makes ${profile}`, async () => {
        await developer.goto(`/projects/${encodeURIComponent(baselineProject)}`)
        await developer.getByRole("main").getByRole("link", { name: "Create service" }).click()
        await developer.getByRole("button", { name: /^Docker image/ }).click()
        const form = developer.getByRole("main")
        await form.getByRole("textbox", { name: "Image" }).fill(image)
        await form.getByRole("textbox", { name: "Name", exact: true }).fill(service)
        await form.getByRole("button", { name: "More settings" }).click()
        await expect(form.getByRole("textbox", { name: "Port" })).toHaveValue(port, {
          timeout: 30_000,
        })
        await expect(form.getByRole("combobox", { name: "Security" })).toHaveText(profile)
        await deployForm(developer)
        await expect(developer).toHaveURL(new RegExp(`/services/Deployment/${service}`), {
          timeout: 30_000,
        })
        await isReady(developer, baselineProject, service)
      })
    }
  } finally {
    if (made)
      await test.step(`the Developer deletes ${name}, its Ingress and its volume`, async () => {
        // A pod that becomes ready meanwhile makes the review out of date.
        await isReady(developer, project, name)
        await deleteService(developer, project, name, {
          also: [`Service ${name}`, `Secret ${name}-env`, `Ingress ${name}`, `Disk ${name}-data`],
          select: [`Disk ${name}-data`],
        })
      })
    await test.step(`the admin deletes ${baselineProject}`, async () => {
      const deleted = await planAndApply(page, baselineProject, [{ op: "deleteProject" }])
      expect(deleted.status, JSON.stringify(deleted)).toBe(200)
      await expect
        .poll(
          async () => {
            const list = (await (await page.request.get("/api/v1/projects")).json()) as ProjectList
            return list.items.some((p) => p.name === baselineProject)
          },
          { timeout: 180_000 },
        )
        .toBe(false)
    })
  }
})
