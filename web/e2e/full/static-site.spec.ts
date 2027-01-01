import { execFile, spawn } from "node:child_process"
import { once } from "node:events"
import { mkdir, mkdtemp, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import { createInterface } from "node:readline"
import { promisify } from "node:util"

import type { Page } from "@playwright/test"

import { projectDocument } from "../api.ts"
import { expect, test } from "../fixtures.ts"
import { deleteService } from "./git.ts"
import { deployForm, invite, member, planAndApply, signInAdmin, toast } from "./members.ts"

// Static websites: a Developer uploads folders that Railpack builds and serves, with the Strict
// security profile the form starts with. The pages are read over HTTP through `kubectl
// port-forward`, as the cluster's admin, whose kubeconfig the script exports.
// scripts/e2e-browser.sh sets ZEABUR_E2E_STATIC_ADMIN_LINK (an admin account's invitation) only
// when Zeabur Builder, a registry and Keel run here.
const env = (name: string) => process.env[name] ?? ""
const adminLink = env("ZEABUR_E2E_STATIC_ADMIN_LINK")
const project = env("ZEABUR_E2E_NAMESPACE")

test.skip(!adminLink, "Zeabur Builder, a registry and Keel are not in this cluster")
test.use({ actionTimeout: 30_000 })

const html = (title: string) => `<!doctype html><title>${title}</title><h1>${title}</h1>\n`

interface Site {
  files: Record<string, string>
  outputDir?: string
}

const plain: Site = { files: { "index.html": html("Plain page") } }

const vite: Site = {
  files: {
    "package.json": JSON.stringify({
      private: true,
      scripts: { build: "vite build" },
      devDependencies: { vite: "^7" },
    }),
    "index.html": `${html("Vite page")}<script type="module" src="/main.js"></script>\n`,
    "main.js": 'document.body.append("from main.js")\n',
  },
}

/** Without a `package.json`, in a folder Railpack does not look in. */
const folder: Site = {
  files: { "site/index.html": html("Folder page"), "site/404.html": html("Not here") },
  outputDir: "site",
}

/** A build that writes two folders, a `start` script that would fail if it ran, and a `Staticfile`
 * that turns the fallback to `index.html` off. */
const built: Site = {
  files: {
    "package.json": JSON.stringify({
      private: true,
      scripts: { build: "node build.js", start: "node -e 'process.exit(1)'" },
    }),
    Staticfile: "index_fallback: false\n",
    "build.js": `const { mkdirSync, writeFileSync } = require("node:fs")
for (const [dir, page] of ${JSON.stringify([
      ["out", html("First folder")],
      [".site/dist", html("Second folder")],
    ])}) {
  mkdirSync(dir, { recursive: true })
  writeFileSync(dir + "/index.html", page)
}
`,
  },
  outputDir: "out",
}

const run = Date.now().toString(36)
const sites = { plain, vite, folder, built }
const nameOf = (site: keyof typeof sites) => `static-${site}-${run}`

const kubectl = async (...args: string[]) =>
  (await promisify(execFile)("kubectl", ["-n", project, ...args], { timeout: 60_000 })).stdout

/** What the service's pod answers for `path`. */
async function get(service: string, path = "/") {
  const forward = spawn(
    "kubectl",
    ["-n", project, "port-forward", `deployment/${service}`, ":8080"],
    { stdio: ["ignore", "pipe", "inherit"] },
  )
  try {
    const exited = once(forward, "exit").then(() => [""])
    const line = once(createInterface({ input: forward.stdout }), "line")
    const [first] = (await Promise.race([line, exited])) as [string]
    const port = /^Forwarding from 127\.0\.0\.1:(\d+)/.exec(first)?.[1]
    expect(port, `port-forward to ${service}: ${first}`).toBeTruthy()
    const response = await fetch(`http://127.0.0.1:${port}${path}`)
    return { status: response.status, text: await response.text() }
  } finally {
    forward.kill()
  }
}

async function deploy(page: Page, name: string, { files, outputDir }: Site) {
  const root = join(await mkdtemp(join(tmpdir(), "zeabur-static-")), name)
  for (const [path, text] of Object.entries(files)) {
    await mkdir(dirname(join(root, path)), { recursive: true })
    await writeFile(join(root, path), text)
  }
  await page.goto(`/projects/${encodeURIComponent(project)}`)
  await page.getByRole("main").getByRole("link", { name: "Create service" }).click()
  await page.getByRole("button", { name: /^Upload a folder/ }).click()
  const form = page.getByRole("main")
  await form.locator("input[type=file][webkitdirectory]").setInputFiles(root)
  await expect(form.getByRole("textbox", { name: "Name" })).toHaveValue(name)
  if (outputDir) {
    await form.getByRole("button", { name: "More settings" }).click()
    await form.getByRole("textbox", { name: "Output folder" }).fill(outputDir)
  }
  await deployForm(page)
  await expect(toast(page, "Uploaded")).toBeVisible({ timeout: 120_000 })
}

async function runs(page: Page, name: string) {
  await expect
    .poll(
      async () => {
        const { services } = await projectDocument(page, project)
        const service = services.find((s) => s.name === name)
        expect(service?.status.word, name).not.toBe("failed")
        return !!service && service.pods.length > 0 && service.pods.every((p) => p.ready)
      },
      { timeout: 900_000, intervals: [5_000] },
    )
    .toBe(true)
  const security = await kubectl(
    "get",
    `deployment/${name}`,
    "-o",
    "jsonpath={.spec.template.spec.securityContext.runAsNonRoot} {.spec.template.spec.containers[0].securityContext}",
  )
  expect(security).toMatch(/^true .*"allowPrivilegeEscalation":false/)
}

test("static websites build from a folder and answer over HTTP", async ({ page, browser }) => {
  test.setTimeout(2_400_000)
  let developerLink = ""
  await test.step("the admin invites a Developer", async () => {
    await signInAdmin(page, adminLink)
    developerLink = await invite(page, "e2e-static-developer", [{ project, role: "developer" }])
  })
  const developer = await member(
    browser,
    developerLink,
    "e2e-static-developer",
    env("ZEABUR_E2E_URL"),
  )
  const made: string[] = []
  try {
    for (const [site, source] of Object.entries(sites))
      await test.step(`the Developer uploads the ${site} website`, async () => {
        const name = nameOf(site as keyof typeof sites)
        await deploy(developer, name, source)
        made.push(name)
      })

    await test.step("a folder with only index.html needs no settings", async () => {
      await runs(developer, nameOf("plain"))
      expect(await get(nameOf("plain"))).toMatchObject({ status: 200, text: html("Plain page") })
      expect(await get(nameOf("plain"), "/missing")).toMatchObject({ status: 404 })
    })

    await test.step("a Vite project needs none either, and its routes open index.html", async () => {
      await runs(developer, nameOf("vite"))
      const index = await get(nameOf("vite"))
      expect(index).toMatchObject({ status: 200 })
      const script = /src="(\/assets\/[^"]+\.js)"/.exec(index.text)?.[1]
      expect(script, index.text).toBeTruthy()
      const asset = await get(nameOf("vite"), script)
      expect(asset).toMatchObject({ status: 200 })
      expect(asset.text).toContain("from main.js")
      expect(await get(nameOf("vite"), "/some/route")).toEqual(index)
    })

    await test.step("the output folder of the form is served, with its 404 page", async () => {
      await runs(developer, nameOf("folder"))
      expect(await get(nameOf("folder"))).toMatchObject({ status: 200, text: html("Folder page") })
      expect(await get(nameOf("folder"), "/missing")).toEqual({
        status: 404,
        text: html("Not here"),
      })
      await runs(developer, nameOf("built"))
      expect(await get(nameOf("built"))).toMatchObject({ status: 200, text: html("First folder") })
      expect(await get(nameOf("built"), "/missing")).toEqual({ status: 404, text: "" })
    })

    await test.step("the build options serve another output folder", async () => {
      const name = nameOf("built")
      await developer.goto(
        `/projects/${encodeURIComponent(project)}/services/Deployment/${name}?tab=settings`,
      )
      await developer.getByRole("button", { name: "Edit Build options" }).click()
      const drawer = developer.getByRole("dialog")
      const field = drawer.getByRole("textbox", { name: "Output folder" })
      await expect(field).toHaveValue("out")
      await field.fill(".site/dist")
      await drawer.getByRole("button", { name: "Review changes" }).click()
      await drawer.getByRole("button", { name: "Save build options" }).click()
      await expect(drawer).toBeHidden({ timeout: 30_000 })
      // An ordinary build reuses the plan that Railpack made for the last one, with its folder.
      const rebuilt = await planAndApply(developer, project, [
        { op: "rebuild", build: name, cachePolicy: "Ignore" },
      ])
      expect(rebuilt.status, JSON.stringify(rebuilt.body)).toBe(200)
      await expect
        .poll(async () => (await get(name)).text, { timeout: 900_000, intervals: [5_000] })
        .toBe(html("Second folder"))
    })
  } finally {
    for (const name of made)
      await test.step(`the Developer deletes ${name} and its Build`, () =>
        deleteService(developer, project, name))
  }
})
