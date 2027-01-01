import type { Page } from "@playwright/test"

import type { ApplyRequest } from "../../src/api/zeabur.ts"
import { change, databases, gate, hold, projectDocument } from "../api"
import { expect, test } from "../fixtures"

const create = "/projects/shop/create"
const search = (page: Page) => page.getByRole("main").getByRole("searchbox")

test("each way to deploy is found by its word, and the sidebar row is current", async ({
  page,
}) => {
  await page.goto("/projects/shop")
  const row = page
    .getByRole("navigation", { name: "Project" })
    .getByRole("link", { name: "Create service" })
  await row.click()
  await expect(page.getByRole("heading", { level: 1, name: "Create service" })).toBeVisible()
  await expect(row).toHaveAttribute("aria-current", "page")
  for (const [word, name] of [
    ["git", /^Deploy from Git/],
    ["folder", /^Upload a folder/],
    ["docker image", /^Docker image/],
    ["compose", /^Docker Compose/],
    ["postgres", /^PostgreSQL Relational/],
    ["mysql", /^MySQL/],
    ["mariadb", /^MariaDB/],
    ["mongo", /^MongoDB/],
    ["redis", /^Dragonfly Redis/],
    ["s3", /^Object storage/],
  ] as const) {
    await search(page).fill(word)
    await expect(page.getByRole("button", { name }).first()).toBeVisible()
  }
  for (const word of ["miniflux", "template"]) {
    await search(page).fill(word)
    await expect(page.getByRole("main").getByRole("link", { name: /^Miniflux/ })).toHaveAttribute(
      "href",
      "/projects/shop/create/template/miniflux",
    )
  }
  await search(page).fill("no such thing")
  await expect(page.getByRole("status").filter({ hasText: "Nothing matches" })).toBeVisible()
  await page.getByRole("link", { name: "Open editor" }).click()
  await expect(page).toHaveURL(/\/create\/yaml$/)
  await expect(page.locator(".cm-content")).toContainText("kind: Deployment")
})

test("a database's form opened by its address waits until the databases are read", async ({
  page,
}) => {
  const { until, release } = gate()
  await hold(page, "getProject", ["shop"], until)
  const [asked] = await Promise.all([
    page.waitForRequest(/\/projects\/shop$/),
    page.goto(`${create}/postgresql`),
  ])
  expect(asked.method()).toBe("GET")
  await expect(page.getByRole("main").getByText("Loading")).toBeAttached()
  await expect(page.getByRole("heading", { level: 1 })).toHaveCount(0)
  release()
  await expect(page.getByRole("heading", { level: 1, name: "Deploy PostgreSQL" })).toBeVisible()
})

const main = (page: Page) => page.getByRole("main")
const field = (page: Page, name: string) => main(page).getByRole("textbox", { name, exact: true })
const deployment = async (page: Page, name: string) =>
  (await projectDocument(page, "shop")).services.find(
    (s) => s.kind === "Deployment" && s.name === name,
  )
const created = (page: Page) => main(page).getByRole("region", { name: "Will be created" })
const deploy = (page: Page, name = "Deploy") =>
  main(page).getByRole("button", { name, exact: true }).click()

/** The demo cluster has no Keel, which Git and uploads need; here it has one. */
const withKeel = (page: Page) =>
  page.route("**/api/v1/cluster/capabilities", async (route) => {
    const response = await route.fetch()
    const body = (await response.json()) as { items: { name: string; existing: boolean }[] }
    const items = body.items.map((c) => (c.name === "image-updates" ? { ...c, existing: true } : c))
    await route.fulfill({ response, json: { ...body, items } })
  })

test("the keyboard opens a pasted image and a database at 390 px", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(create)
  await expect(search(page)).toBeFocused()
  await page.keyboard.insertText("ghcr.io/example/jobs:1")
  await page.keyboard.press("Enter")
  await expect(page).toHaveURL(/\/create\/image$/)
  await expect(field(page, "Image")).toHaveValue("ghcr.io/example/jobs")
  await expect(field(page, "Version")).toHaveValue("1")
  await expect(field(page, "Name")).toHaveValue("jobs")
  await main(page).getByRole("link", { name: "Create service" }).click()

  await search(page).fill("mariadb")
  await search(page).press("Tab")
  await page.keyboard.press("Enter")
  await expect(page.getByRole("heading", { level: 1, name: "Deploy MariaDB" })).toBeVisible()
})

test("a slow repository list keeps the URL entered while waiting", async ({ page }) => {
  await withKeel(page)
  let answer = () => {}
  const ready = new Promise<void>((resolve) => (answer = resolve))
  await page.route("**/projects/shop/github-app", async (route) => {
    await ready
    await route.fulfill({
      json: {
        installations: [
          {
            account: "acme",
            id: 1,
            refreshedAt: "2026-10-01T01:00:00Z",
            repositories: Array.from({ length: 1000 }, (_, i) => ({
              fullName: "acme/app" + i,
              defaultBranch: "main",
              private: false,
            })),
          },
        ],
      },
    })
  })
  await page.goto(create + "/git")
  const url = "https://example.org/acme/web.git"
  await field(page, "Repository").fill(url)
  await expect(field(page, "Name")).toHaveValue("web-2")
  answer()
  await expect(main(page).getByText("Git URL", { exact: true })).toBeVisible()
  await expect(field(page, "Repository")).toHaveValue(url)
})

test("a failed repository read keeps the URL usable", async ({ page }) => {
  await withKeel(page)
  await page.route("**/projects/shop/github-app", (route) =>
    route.fulfill({ status: 403, json: { status: 403, title: "Can't read repositories" } }),
  )
  await page.goto(create + "/git")
  await field(page, "Repository").fill("https://github.com/acme/web")
  await expect(field(page, "Name")).toHaveValue("web-2")
  await expect(main(page)).toContainText("Couldn't load the repository list")
})

test("a managed Compose service reports the missing temporary folder and a taken store name", async ({
  page,
}) => {
  await page.goto("/projects/lab/create/compose")
  await main(page)
    .getByRole("textbox", { name: "Compose file" })
    .fill("services: {files: {image: 'postgres:17', tmpfs: /scratch}}")
  await expect(created(page)).toContainText("PostgreSQL")
  await expect(main(page)).toContainText("separate temporary folder at /scratch")
  await deploy(page)
  await expect(main(page).getByRole("alert")).toContainText("already has this name")
})

test("a public repository with a Dockerfile deploys without More settings", async ({ page }) => {
  await withKeel(page)
  await page.goto(create)
  await search(page).fill("github.com/acme/web")
  await page.getByRole("button", { name: /^Deploy from Git/ }).click()
  await expect(field(page, "Repository")).toHaveValue("https://github.com/acme/web")
  expect(await deployment(page, "storefront")).toBeUndefined()
  await field(page, "Name").fill("storefront")
  await expect(created(page)).toContainText("storefront-shop.apps.example.com")
  await deploy(page)
  await expect(page).toHaveURL(/\/services\/Deployment\/storefront/)
  const service = await deployment(page, "storefront")
  expect(service?.containers[0].ports).toContainEqual(expect.objectContaining({ port: 3000 }))
})

test("a repository Zeabur can't look into asks how to build it", async ({ page }) => {
  await withKeel(page)
  await page.goto(`${create}/git`)
  await field(page, "Repository").fill("https://gitlab.com/acme/private")
  await expect(main(page).getByRole("combobox", { name: "Build with" })).toBeVisible()
  await expect(main(page).getByRole("radio", { name: /^Deploy key/ })).toBeVisible()
})

test.describe(() => {
  test.use({ demoEnv: { ZEABUR_DEMO_KEEL: "1" } })
  test("the output folder of a static website is kept for the build options", async ({ page }) => {
    await page.goto(`${create}/git`)
    await field(page, "Repository").fill("https://gitlab.com/acme/handbook")
    await field(page, "Name").fill("handbook")
    await main(page).getByRole("button", { name: "More settings" }).click()
    await field(page, "Output folder").fill("site/../public")
    await deploy(page)
    await expect(main(page)).toContainText("A folder in the root directory, like dist.")
    await field(page, "Output folder").fill("./site/public/")
    await deploy(page)
    await expect(page).toHaveURL(/\/services\/Deployment\/handbook/)

    await page.getByRole("tab", { name: "Settings" }).click()
    await page.getByRole("button", { name: "Edit Build options" }).click()
    const drawer = page.getByRole("dialog")
    await expect(drawer.getByRole("textbox", { name: "Output folder" })).toHaveValue("site/public")
  })
})

test("an image is deployed with one click, and only what is missing is asked", async ({ page }) => {
  await page.goto(`${create}/image`)
  await deploy(page)
  await expect(field(page, "Image")).toBeFocused()
  await expect(field(page, "Port")).toHaveCount(0)
  await field(page, "Image").fill("nginx:1.29")
  await field(page, "Name").fill("landing")
  await deploy(page)
  await expect(page).toHaveURL(/\/services\/Deployment\/landing/)
})

test("a registry on a private network still lets you deploy with a manual port", async ({
  page,
}) => {
  const image = "registry.test:5000/acme/store:1"
  await page.route("**/api/v1/projects/shop/images/inspect", (route) =>
    route.fulfill({ json: { image, exposedPorts: [], user: "", unreadable: "private-address" } }),
  )
  await page.goto(`${create}/image`)
  await main(page).getByRole("button", { name: "More settings" }).click()
  await field(page, "Image").fill(image)
  await field(page, "Name").fill("store")
  await expect(main(page).getByText(/This registry is on a private network/)).toBeVisible()
  await field(page, "Port").fill("4321")
  const plan = page.waitForRequest((r) => r.method() === "POST" && r.url().endsWith("/plan"))
  await deploy(page)
  const body = (await plan).postData()
  expect(body).toContain(image)
  expect(body).toContain('"port":4321')
  await expect(page).toHaveURL(/\/services\/Deployment\/store/)
})

test("a click on Deploy waits for the image to be read, and an edit drops it", async ({ page }) => {
  let answer = () => {}
  const read = () => new Promise<void>((resolve) => (answer = resolve))
  let held = read()
  await page.route("**/api/v1/projects/shop/images/inspect", async (route) => {
    await held
    await route.continue()
  })
  const planned: string[] = []
  await page.route("**/api/v1/projects/shop/plan", async (route) => {
    planned.push(route.request().postData() ?? "")
    const response = await route.fetch()
    const plan = await response.json()
    // A plan with a high risk opens its review.
    await route.fulfill({ response, json: { ...plan, risk: { ...plan.risk, level: "high" } } })
  })
  await page.goto(`${create}/image`)
  await main(page).getByRole("button", { name: "More settings" }).click()
  const button = main(page).getByRole("button", { name: "Deploy", exact: true })
  await field(page, "Image").fill("nginx:1.29")
  await button.click()
  await expect(button).toBeDisabled()
  await field(page, "Name").fill("typed-later")
  await expect(button).toBeEnabled()
  answer()
  await expect(field(page, "Port")).toHaveValue("8080")
  expect(planned).toEqual([])

  held = read()
  await field(page, "Image").fill("nginx:1.28")
  await button.click()
  await expect(button).toBeDisabled()
  expect(planned).toEqual([])
  answer()
  await expect(page.getByRole("dialog", { name: "Deploy typed-later" })).toBeVisible()
  // The review plans the same changes again.
  expect([...new Set(planned)]).toEqual([expect.stringMatching(/"nginx:1.28".*"port":8080/)])
})

test("a plan with something to decide is confirmed once, in its review", async ({ page }) => {
  const sent: ApplyRequest[] = []
  let plans = 0
  page.on("request", (request) => {
    if (request.url().endsWith("/projects/shop/plan")) plans += 1
    if (request.url().endsWith("/projects/shop/apply"))
      sent.push(request.postDataJSON() as ApplyRequest)
  })
  await page.route("**/api/v1/projects/shop/plan", async (route) => {
    const response = await route.fetch()
    const plan = await response.json()
    await route.fulfill({
      response,
      json: { ...plan, risk: { level: "high", reasons: plan.risk.reasons } },
    })
  })
  await page.goto(`${create}/image`)
  await field(page, "Image").fill("nginx:1.29")
  await field(page, "Name").fill("careful")
  await deploy(page)
  const review = page.getByRole("dialog", { name: "Deploy careful" })
  await expect(review).toBeVisible()
  await expect(review.getByRole("button", { name: "Create", exact: true })).toBeEnabled()
  // The review shows the plan that raised the question.
  expect(plans).toBe(1)
  expect(sent).toEqual([])
  expect(await deployment(page, "careful")).toBeUndefined()
  await review.getByRole("button", { name: "Create", exact: true }).click()
  await expect(page).toHaveURL(/\/services\/Deployment\/careful/)
  expect((await deployment(page, "careful"))?.containers[0].image).toBe("nginx:1.29")
  expect(sent).toMatchObject([
    { changes: [{ op: "createImageService", name: "careful", image: "nginx:1.29" }] },
  ])
})

test("a Compose file is read as it is pasted, then deployed", async ({ page }) => {
  await page.goto(`${create}/compose`)
  await main(page)
    .getByRole("textbox", { name: "Compose file" })
    .fill("services:\n  front:\n    image: nginx:1.29\n  jobs:\n    image: ghcr.io/acme/jobs:2\n")
  await expect(created(page)).toContainText("front")
  await expect(created(page)).toContainText("jobs")
  await deploy(page)
  await expect(page).toHaveURL(/\/projects\/shop(\?|$)/)
  await expect(main(page).getByText("front", { exact: true }).first()).toBeVisible()
})

test("a database in a Compose file is made by its operator, and its service reads the key", async ({
  page,
}) => {
  await page.goto(`${create}/compose`)
  await main(page)
    .getByRole("textbox", { name: "Compose file" })
    .fill(
      "services:\n  shopfront:\n    image: nginx:1.29\n    environment:\n      DATABASE_URL: postgres://postgres:pw@stock:5432/postgres\n  stock:\n    image: postgres:17\n    environment: {POSTGRES_PASSWORD: pw}\n",
    )
  await expect(created(page)).toContainText("PostgreSQL")
  await main(page).getByRole("button", { name: "View YAML" }).click()
  const yaml = page.getByRole("dialog")
  await expect(yaml).toContainText("kind: Cluster")
  await expect(yaml).toContainText("name: stock-app")
  await expect(yaml).not.toContainText("postgres:17")
})

test("View YAML shows what the form creates, and creates nothing", async ({ page }) => {
  await page.goto(`${create}/postgresql`)
  await field(page, "Name").fill("ledger")
  await main(page).getByRole("button", { name: "View YAML" }).click()
  const drawer = page.getByRole("dialog")
  await expect(drawer).toContainText("kind: Cluster")
  await expect(drawer).toContainText("name: ledger")
  await page.keyboard.press("Escape")
  await expect(page).toHaveURL(/\/create\/postgresql$/)
})

test("what the cluster lacks is named before its install opens", async ({ page }) => {
  await page.goto(create)
  const git = page.getByRole("button", { name: /^Deploy from Git/ })
  await expect(git).toContainText("Needs Keel, which isn't installed yet")
  await git.click()
  await expect(page.getByRole("dialog")).toContainText("Keel")
})

test("someone who may only view the project sees why it is closed", async ({ page }) => {
  await page.route("**/api/v1/projects/shop/namespace", async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), readOnly: true } })
  })
  await page.route("**/api/v1/projects/shop/creatable", async (route) => {
    const response = await route.fetch()
    const body = await response.json()
    for (const kind of body.items) kind.access = { allowed: false, denied: true }
    await route.fulfill({ response, json: body })
  })
  await page.goto("/projects/shop")
  await expect(
    page.getByRole("main").getByRole("button", { name: "Create service" }),
  ).toBeDisabled()
  await page.goto(create)
  await expect(page.getByRole("main")).toContainText("You can't add services to shop")
  await expect(search(page)).toHaveCount(0)
  await page.goto("/projects/shop/objects")
  const add = main(page).getByRole("link", { name: "Create", exact: true })
  const kinds = main(page).getByRole("link", { name: "See all objects by kind" })
  await expect(kinds).toBeVisible()
  await expect(add).toBeHidden()
  await kinds.click()
  await expect(main(page).getByRole("heading", { name: "All objects" })).toBeVisible()
  await expect(add).toBeHidden()
})

test("a new database is used by the services picked, and opens its own page", async ({ page }) => {
  await page.goto(create)
  await page.getByRole("button", { name: /^PostgreSQL Relational/ }).click()
  await expect(main(page).getByRole("radio", { name: /A copy on each of 2/ })).toBeChecked()
  await field(page, "Name").fill("ledger")
  const ledger = async () => (await databases(page, "shop")).find((db) => db.name === "ledger")
  expect(await ledger()).toBeUndefined()
  await main(page).getByRole("checkbox", { name: "api", exact: true }).click()
  await expect(main(page)).toContainText("api will get ")
  await deploy(page, "Create")
  await expect(page).toHaveURL(/\/databases\/postgresql\/ledger/)
  await expect(page.getByRole("heading", { level: 1, name: "ledger" })).toBeVisible()
  const saved = await ledger()
  expect(saved).toMatchObject({ kind: "Cluster", connection: { secretName: "ledger-app" } })
  expect((await deployment(page, "api"))?.containers[0].env).toContainEqual(
    expect.objectContaining({
      source: expect.objectContaining({ kind: "Secret", name: "ledger-app" }),
    }),
  )
})

test("a port that arrives while the person is in its field gives way to what they type", async ({
  page,
}) => {
  let read!: () => void
  await hold(page, "inspectImage", ["shop", { image: "" }], new Promise((done) => (read = done)))
  await page.goto(`${create}/image`)
  await field(page, "Image").fill("ghcr.io/example/jobs:1")
  await page.getByRole("button", { name: "More settings" }).click()
  const port = field(page, "Port")
  await port.click()
  read()
  await expect(port).toHaveValue("8080")
  await page.keyboard.type("3000")
  await expect(port).toHaveValue("3000")
})

test("an example inserted before the editor has loaded shows in it", async ({ page }) => {
  let load = () => {}
  const loaded = new Promise<void>((done) => (load = done))
  await page.route(/\/assets\/yaml-editor-[^/]*\.js$/, async (route) => {
    await loaded
    await route.continue()
  })
  await page.goto(`${create}/yaml`)
  await page.getByRole("button", { name: "Insert example" }).click()
  await page.getByRole("menuitem", { name: "ConfigMap" }).click()
  await expect(page.getByRole("main")).toContainText("2 documents")
  await expect(page.locator(".cm-content")).toHaveCount(0)
  load()
  await expect(page.locator(".cm-content")).toContainText("kind: Deployment")
  await expect(page.locator(".cm-content")).toContainText("kind: ConfigMap")
})

/** The project's storage without a default class. */
const withoutDefault = (page: Page) =>
  change(page, "getProjectStorage", ["shop"], (storage) => ({
    ...storage,
    classes:
      "items" in storage.classes
        ? { items: storage.classes.items.map((c) => ({ ...c, default: false })) }
        : storage.classes,
  }))

test("without a default storage class, an object store asks for one before it is created", async ({
  page,
}) => {
  await withoutDefault(page)
  const planned: string[] = []
  page.on("request", (request) => {
    if (request.method() === "POST") planned.push(new URL(request.url()).pathname)
  })
  await page.goto(create)
  await search(page).fill("s3")
  await page.getByRole("button", { name: /^Object storage/ }).click()
  await field(page, "Name").fill("media")
  await main(page).getByRole("button", { name: "Create", exact: true }).click()
  const storageClass = main(page).getByRole("combobox", { name: "Storage class" })
  await expect(storageClass).toBeFocused()
  await expect(storageClass).toHaveAttribute("aria-invalid", "true")
  await expect(main(page)).toContainText("Choose one, or the disk stays pending.")
  expect(planned).toEqual([])

  await storageClass.click()
  await page.getByRole("option", { name: /local-path/ }).click()
  await expect(main(page)).not.toContainText("the disk stays pending")
  await expect(storageClass).toContainText("local-path")
  await deploy(page, "Create")
  await expect(page.getByRole("heading", { level: 1, name: "media" })).toBeVisible()
})

test("Compose drops a domain when its port goes away", async ({ page }) => {
  await page.goto(create + "/compose")
  const file = main(page).getByRole("textbox", { name: "Compose file" })
  const yaml = "services:\n  front:\n    image: nginx:1.29\n"
  await file.fill(yaml + '    ports: ["8080:80"]\n')
  await main(page).getByText("Open to the internet", { exact: true }).click()
  const domain = main(page).getByRole("textbox", { name: "Open to the internet" })
  await domain.fill("front.example.org")
  await expect(created(page)).toContainText("front.example.org")
  await file.fill(yaml)
  await expect(domain).toBeHidden()
  await expect(created(page)).not.toContainText("front.example.org")
})
