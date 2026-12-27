import type { Page } from "@playwright/test"

import type { ProjectDocument } from "../../src/api/zeabur.ts"
import * as api from "../api.ts"
import { expect, pageBar, test } from "../fixtures.ts"
import { deleteService } from "./git.ts"
import { invite, member, signInAdmin } from "./members.ts"

// Deploy from Git: a Developer deploys a small public repository with its Dockerfile from its
// default branch; the service is building until Zeabur Builder pushes the first image, then Keel
// moves it there and it runs. A branch that does not exist fails the service at once.
// scripts/e2e-browser.sh sets, besides ZEABUR_E2E_URL and ZEABUR_E2E_NAMESPACE:
//
//   ZEABUR_E2E_GIT_ADMIN_LINK  an invitation for `e2e-git-admin`, an admin account (`invite --admin`);
//                             set only when Zeabur Builder, a registry and Keel run here
//   ZEABUR_E2E_GIT_REPOSITORY  the repository, by default traefik/whoami (Dockerfile, port 80)
//   ZEABUR_E2E_GIT_BUILDER     how to build it, Dockerfile (default) or Railpack
//   ZEABUR_E2E_GIT_PORT        the port it listens on, by default 80
const env = (name: string, fallback = "") => process.env[name] ?? fallback
const adminLink = env("ZEABUR_E2E_GIT_ADMIN_LINK")
const project = env("ZEABUR_E2E_NAMESPACE")
const zeabur = env("ZEABUR_E2E_URL")
const repository = env("ZEABUR_E2E_GIT_REPOSITORY", "https://github.com/traefik/whoami")
const builder = env("ZEABUR_E2E_GIT_BUILDER", "Dockerfile")
const port = env("ZEABUR_E2E_GIT_PORT", "80")

test.skip(!adminLink, "Zeabur Builder, a registry and Keel are not in this cluster")
test.use({ actionTimeout: 30_000 })

const name = `git-${Date.now().toString(36)}`
const whoami = repository === "https://github.com/traefik/whoami"

async function deploy(page: Page, service: string, branch = "") {
  await page.goto(`/projects/${encodeURIComponent(project)}`)
  await page.getByRole("main").getByRole("link", { name: "Create service" }).click()
  await page.getByRole("button", { name: /^Deploy from Git/ }).click()
  const form = page.getByRole("main")
  // Deploy is pressed while Zeabur still reads the address, and goes on once the read answers.
  let release!: () => void
  const read = new Promise<void>((resolve) => (release = resolve))
  await api.hold(page, "inspectGitRepository", [{ url: repository }], read)
  await form.getByRole("textbox", { name: "Repository" }).fill(repository)
  const branchBox = form.getByRole("textbox", { name: "Branch" })
  await expect(branchBox).toHaveValue("")
  await expect(branchBox).toHaveAttribute("placeholder", "Default branch")
  if (branch) await branchBox.fill(branch)
  await form.getByRole("textbox", { name: "Name", exact: true }).fill(service)
  await form.getByRole("button", { name: "More settings" }).click()
  await form.getByRole("combobox", { name: "Build with" }).click()
  await page.getByRole("option", { name: builder, exact: true }).click()
  await form.getByRole("textbox", { name: "Port" }).fill(port)
  await form.getByRole("button", { name: "Deploy", exact: true }).click()
  await expect(form).toContainText("Checking the address…")
  release()
  await expect(page).toHaveURL(new RegExp(`/services/Deployment/${service}`), { timeout: 60_000 })
}

const servicePath = (service: string) =>
  `/projects/${encodeURIComponent(project)}/services/Deployment/${service}`

test("a Developer deploys a public repository from Git", async ({ page, browser }) => {
  test.setTimeout(1_200_000)
  let developerLink = ""
  await test.step("the admin invites a Developer", async () => {
    await signInAdmin(page, adminLink)
    developerLink = await invite(page, "e2e-git-developer", [{ project, role: "developer" }])
  })
  await test.step("Zeabur reads from its Deployment that this Zeabur Builder takes grants by UID", async () => {
    const answer = await page.request.get(`${zeabur}/api/v1/cluster/github-app`)
    expect(answer.ok()).toBe(true)
    expect(await answer.json()).not.toHaveProperty("builderUpdate")
  })
  const developer = await member(browser, developerLink, "e2e-git-developer", zeabur)
  const made: string[] = []
  try {
    await test.step("a branch that does not exist fails at once, with the Builder's message", async () => {
      const broken = `${name}-nobranch`
      await deploy(developer, broken, "no-such-branch-e2e")
      made.push(broken)
      await developer.goto(servicePath(broken))
      const status = pageBar(developer).getByRole("status")
      await expect(status).toContainText("Build failed", { timeout: 120_000 })
      const main = developer.getByRole("main")
      const message = "no branch or tag `no-such-branch-e2e`"
      await main.getByRole("button", { name: "See the diagnosis" }).click()
      const why = developer.getByRole("dialog")
      await expect(why).toContainText(message, { timeout: 60_000 })
      await why.getByRole("link", { name: "See the build" }).click()
      await expect(main).toContainText("Can't get the source")
      await expect(main).toContainText(message)
    })

    await test.step("the Developer fills in the repository and deploys it", async () => {
      await deploy(developer, name)
      made.push(name)
    })

    const servicePage = servicePath(name)
    await test.step("the service is building, not failing to pull its image", async () => {
      await developer.goto(servicePage)
      const status = pageBar(developer).getByRole("status")
      await expect(status).toContainText(/Building|Running/, { timeout: 60_000 })
      await expect(status).not.toContainText("Failed")
    })

    await test.step("the first image arrives and the service runs", async () => {
      let moved = false
      await expect
        .poll(
          async () => {
            const answer = await developer.request.get(
              `/api/v1/projects/${encodeURIComponent(project)}`,
            )
            const body = (await answer.json()) as ProjectDocument
            const service = body.services.find((s) => s.name === name)
            expect(service?.status.word).not.toBe("failed")
            // The pod of the placeholder image is still there while the built one starts.
            if (moved) expect(service?.status.health).not.toBe("fail")
            moved = !!service?.containers.every((c) => !c.image?.endsWith(":pending"))
            return !!service && service.pods.length > 0 && service.pods.every((p) => p.ready)
          },
          { timeout: 900_000, intervals: [1_000] },
        )
        .toBe(true)
      await developer.goto(`${servicePage}?tab=deployments`)
      await expect(developer.getByRole("main")).toContainText("Built")
      await expect(
        developer.getByRole("button", { name: "Roll back to this version" }),
      ).toHaveCount(0)
      if (whoami) {
        await expect(developer.getByText("github.com/traefik/whoami.git")).toBeVisible()
        await expect(developer.getByText("Branch master")).toBeVisible()
      }
    })
  } finally {
    for (const service of made) {
      await test.step(`the Developer deletes ${service} and its Build`, () =>
        deleteService(developer, project, service))
    }
  }
})
