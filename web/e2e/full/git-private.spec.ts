import { execFileSync } from "node:child_process"
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

import type { Page } from "@playwright/test"

import type { ProjectDocument } from "../../src/api/zeabur.ts"
import { comeBack, expect, test } from "../fixtures.ts"
import { deleteService } from "./git.ts"
import { invite, member, signInAdmin } from "./members.ts"

// Deploy from Git with a deploy key, against a real private repository on GitHub whose
// Dockerfile serves a page on port 8080. The deploy makes the key and the form then shows its
// public half. Until the key is on the repository the service fails
// with GitHub's refusal; once it is, the service builds and runs; when the key is taken off
// again the next poll fails and the service says so. Skipped unless E2E_PRIVATE_GIT_REPO is set.
//
//   E2E_PRIVATE_GIT_REPO   the repository, e.g. git@github.com:zeabur-oss/oss-private-git-demo.git
//   E2E_PRIVATE_GIT_TEXT   text its index.html holds
//   E2E_GH_DEPLOY_KEY=1    add the key (read-only) and remove it with `gh repo deploy-key`, as
//                          the account `gh` is signed in with; otherwise the test prints the key
//                          and waits for someone to add it, then to remove it
//
// scripts/e2e-browser.sh passes E2E_PRIVATE_GIT_* through and sets
// ZEABUR_E2E_GIT_PRIVATE_ADMIN_LINK when Zeabur Builder runs in the cluster.
const env = (name: string, fallback = "") => process.env[name] ?? fallback
const repository = env("E2E_PRIVATE_GIT_REPO")
const text = env("E2E_PRIVATE_GIT_TEXT", "Built by Zeabur from a private repository.")
const useGh = env("E2E_GH_DEPLOY_KEY") === "1"
const adminLink = env("ZEABUR_E2E_GIT_PRIVATE_ADMIN_LINK")
const project = env("ZEABUR_E2E_NAMESPACE")
const zeabur = env("ZEABUR_E2E_URL")

test.skip(!repository, "E2E_PRIVATE_GIT_REPO is not set")
test.skip(!adminLink, "Zeabur Builder, a registry and Keel are not in this cluster")
test.use({ actionTimeout: 30_000 })

const name = `git-private-${Date.now().toString(36)}`
const ghRepo = /github\.com[:/]([^/]+\/[^/]+?)(\.git)?$/.exec(repository)?.[1] ?? ""
const keyTitle = `zeabur-oss-e2e-${new Date().toISOString().slice(0, 10)}`
const servicePath = `/projects/${encodeURIComponent(project)}/services/Deployment/${name}`

const gh = (...args: string[]) => execFileSync("gh", args, { encoding: "utf8" })

/** The deploy keys on the repository that are `publicKey`, by id. */
function keyIds(publicKey: string): number[] {
  const blob = publicKey.split(" ")[1]
  const keys = JSON.parse(gh("repo", "deploy-key", "list", "-R", ghRepo, "--json", "id,key")) as {
    id: number
    key: string
  }[]
  return keys.filter((k) => k.key.split(" ")[1] === blob).map((k) => k.id)
}

async function addKey(publicKey: string) {
  if (!useGh) {
    console.log(`E2E_DEPLOY_KEY_ADD ${ghRepo} ${keyTitle} ${publicKey}`)
    return
  }
  const dir = mkdtempSync(join(tmpdir(), "zeabur-e2e-"))
  try {
    const file = join(dir, "key.pub")
    writeFileSync(file, `${publicKey}\n`)
    gh("repo", "deploy-key", "add", file, "-R", ghRepo, "-t", keyTitle)
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
}

function removeKey(publicKey: string) {
  if (!useGh) {
    console.log(`E2E_DEPLOY_KEY_REMOVE ${ghRepo} ${publicKey}`)
    return
  }
  for (const id of keyIds(publicKey)) gh("repo", "deploy-key", "delete", String(id), "-R", ghRepo)
}

const serviceOf = async (page: Page) => {
  const answer = await page.request.get(`/api/v1/projects/${encodeURIComponent(project)}`)
  return ((await answer.json()) as ProjectDocument).services.find((s) => s.name === name)
}

test("a Developer deploys a private repository with a deploy key", async ({ page, browser }) => {
  test.setTimeout(1_800_000)
  let developerLink = ""
  await test.step("the admin invites a Developer", async () => {
    await signInAdmin(page, adminLink)
    developerLink = await invite(page, "e2e-git-private-developer", [
      { project, role: "developer" },
    ])
  })
  const developer = await member(browser, developerLink, "e2e-git-private-developer", zeabur)

  let publicKey = ""
  await test.step("the Developer deploys it, then gets the deploy key it made", async () => {
    await developer.goto(`/projects/${encodeURIComponent(project)}`)
    await developer.getByRole("main").getByRole("link", { name: "Create service" }).click()
    await developer.getByRole("button", { name: /^Deploy from Git/ }).click()
    const form = developer.getByRole("main")
    await form.getByRole("textbox", { name: "Repository" }).fill(repository)
    await form.getByRole("radio", { name: /^Deploy key/ }).click()
    await form.getByRole("combobox", { name: "Build with" }).click()
    await developer.getByRole("option", { name: "Dockerfile", exact: true }).click()
    await form.getByRole("textbox", { name: "Name", exact: true }).fill(name)
    await form.getByRole("textbox", { name: "Port" }).fill("8080")
    await form.getByRole("button", { name: "View YAML" }).click()
    const yaml = developer.getByRole("dialog")
    await expect(yaml).toContainText(`${name}-git`)
    await expect(yaml).not.toContainText("PRIVATE KEY")
    await developer.keyboard.press("Escape")
    await form.getByRole("button", { name: "Deploy", exact: true }).click()
    const key = form.getByRole("textbox", { name: "Public key" })
    await expect(key).toHaveValue(/^ssh-ed25519 \S+ zeabur /, { timeout: 60_000 })
    publicKey = await key.inputValue()
    await expect(form).toContainText("without write access")
    await form.getByRole("button", { name: "Open service page" }).click()
    await expect(developer).toHaveURL(new RegExp(servicePath))
  })

  try {
    await test.step("before the key is on the repository, the service fails with GitHub's refusal", async () => {
      await developer.goto(servicePath)
      const main = developer.getByRole("main")
      await expect(developer.getByRole("region", { name: "Status" })).toContainText(
        "Build failed",
        {
          timeout: 180_000,
        },
      )
      await main.getByRole("button", { name: "Why and what to do" }).click()
      const why = developer.getByRole("dialog")
      await expect(why).toContainText(/refused the (deploy )?key/, { timeout: 60_000 })
      await developer.keyboard.press("Escape")
      await main.getByRole("link", { name: "See the build" }).click()
      await expect(main).toContainText("Can't get the source")
    })

    await test.step("once the key is added, the service builds from main and runs", async () => {
      await addKey(publicKey)
      await expect
        .poll(
          async () => {
            const service = await serviceOf(developer)
            return !!service && service.pods.length > 0 && service.pods.every((p) => p.ready)
          },
          { timeout: 900_000, intervals: [10_000] },
        )
        .toBe(true)
      await developer.goto(`${servicePath}?tab=deployments`)
      const main = developer.getByRole("main")
      await expect(main).toContainText("Built")
      await expect(main).toContainText(/oss-private-git-demo\.git@main|\.git@main/)
      const pod = (await serviceOf(developer))?.pods[0]?.name ?? ""
      const file = await developer.request.get(
        `/api/v1/projects/${encodeURIComponent(project)}/pods/${pod}/files/content?path=${encodeURIComponent("/www/index.html")}`,
      )
      expect(file.status()).toBe(200)
      expect(await file.text()).toContain(text)
    })

    await test.step("when the key is removed, the service says new commits cannot be fetched", async () => {
      removeKey(publicKey)
      await developer.goto(servicePath)
      const main = developer.getByRole("main")
      // Nothing in the project moves when the next look for commits is refused.
      await expect(async () => {
        await comeBack(developer)
        await expect(main).toContainText(/refused the (deploy )?key/, { timeout: 5_000 })
      }).toPass({ timeout: 300_000 })
      const service = await serviceOf(developer)
      expect(service?.pods.every((p) => p.ready)).toBe(true)
    })
  } finally {
    if (useGh && publicKey) removeKey(publicKey)
    await deleteService(developer, project, name)
  }
})
