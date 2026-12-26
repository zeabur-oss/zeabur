// The screenshots of the documentation and oss.zeabur.com (sets.ts), from the in-memory demo
// (crates/zeabur-api/examples/demo.rs). Each test is one image, named by its title. Kept in git in
// each locale's docs folder, light only: docs/images/shots/<id>.avif for English,
// docs/zh-TW/images/shots/<id>.avif for a translation. A page links its locale's image by a
// relative path, such as ../images/shots/<id>.avif.
// Prefer structural selectors. Match localized names in all three languages.
import type { Locator, Page } from "@playwright/test"
import { expect, test } from "./fixtures.ts"

const dialog = '[data-slot="dialog-content"]'
const drawer = '[data-slot="drawer"]'
const advanceDrawer = (page: Page) =>
  page.locator(`${drawer} [data-slot="dialog-footer"] button:visible`).last().click()
// Section puts its ID on the heading.
const section = (id: string) => `section[aria-labelledby="${id}"]`

// Zeabur pages, from the demo.
test("git-builds", async ({ page, shot }) => {
  await page.goto("/projects/blog/services/Deployment/docs?tab=deployments", {
    waitUntil: "networkidle",
  })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: "main" })
})
test("service-overview", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: "main" })
})
test("project-services", async ({ page, shot }) => {
  await page.goto("/projects/shop", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: "main" })
})
test("existing-namespaces", async ({ page, shot }) => {
  await page.goto("/projects", { waitUntil: "networkidle" })
  await expect(page.locator(`${section("projects-other")} table tbody tr`).first()).toBeVisible()
  await shot({ clip: section("projects-other") })
})
test("database-overview", async ({ page, shot }) => {
  await page.goto("/projects/shop/databases/postgresql/orders", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: "main" })
})
test("database-connection", async ({ page, shot }) => {
  await page.goto("/projects/shop/databases/postgresql/orders?tab=connection", {
    waitUntil: "networkidle",
  })
  await expect(
    page.locator(`${section("connected-services")} a[href*="tab=variables"]`),
  ).toBeVisible()
  await expect(page.locator(`${section("connection-details")} dd`).first()).toBeVisible()
  await shot({ clip: "main" })
})
test("object-storage", async ({ page, shot }) => {
  await page.goto("/projects/lab/object-storage/files", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: "main" })
})
test("cron-job", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/CronJob/nightly-report", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: "main" })
})
test("service-variables", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=variables", {
    waitUntil: "networkidle",
  })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: "main" })
})
/** The group of the Settings tab that holds a setting. */
const settingsGroup = (id: string) => `[role="tabpanel"] section:has(#${id})`
test("service-storage", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/StatefulSet/redis?tab=settings", {
    waitUntil: "networkidle",
  })
  await expect(page.locator("#storage")).toBeVisible()
  await shot({ clip: settingsGroup("storage") })
})
test("service-networking", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=networking", {
    waitUntil: "networkidle",
  })
  await expect(page.locator(section("net-public"))).toBeVisible()
  await shot({ clip: "main" })
})
test.describe(() => {
  test.use({ demo: { ZEABUR_DEMO_RKE2: "1" } })
  test("cluster-nodes", async ({ page, shot }) => {
    await page.goto("/cluster", { waitUntil: "networkidle" })
    await expect(page.locator("#cluster-nodes")).toBeVisible()
    await shot({ clip: "#cluster-nodes" })
  })
})
test("cluster-events", async ({ page, shot }) => {
  await page.goto("/cluster/events", { waitUntil: "networkidle" })
  await expect(page.locator('main a[href*="source=events"]').first()).toBeVisible()
  await shot({ clip: "main" })
})
test("cluster-components", async ({ page, shot }) => {
  await page.goto("/cluster/components", { waitUntil: "networkidle" })
  await expect(page.locator("#components-available li").first()).toBeVisible()
  await shot({
    clip: "main",
    until: "#components-available li:nth-of-type(4)",
  })
})
// Notification channels (docs/zh-TW/cluster/notifications.mdx).
test("notify-channel-add", async ({ page, shot }) => {
  await page.goto("/cluster/settings#cluster-notifications", { waitUntil: "networkidle" })
  await expect(page.locator('#cluster-notifications [data-slot="card"]')).toBeVisible()
  await page.locator("#cluster-notifications button").first().click()
  await page.locator(`${drawer} input[maxlength="30"]`).fill("ops-slack")
  await page
    .locator(`${drawer} input[type="password"]`)
    .fill("https://hooks.slack.com/services/T0000/B0000/XXXXXXXX")
  const event = page
    .locator(drawer)
    .getByRole("checkbox", { name: /^(Server not ready|伺服器未就緒|服务器未就绪)$/ })
  await event.check()
  await expect(event).toBeChecked()
  await shot({ clip: drawer })
})
test("notify-channels", async ({ page, shot }) => {
  await page.goto("/cluster/settings#cluster-notifications", { waitUntil: "networkidle" })
  await expect(page.locator('#cluster-notifications [data-slot="card"]')).toBeVisible()
  await shot({ clip: "#cluster-notifications" })
})
// Inviting a member (docs/zh-TW/cluster/members.mdx).
test("members-list", async ({ page, shot }) => {
  await page.goto("/members", { waitUntil: "networkidle" })
  await expect(page.locator("main button", { hasText: "Bob Chen" })).toBeVisible()
  await shot({ clip: "main" })
})
// API tokens (docs/zh-TW/reference/api-tokens.mdx).
test("api-tokens-list", async ({ page, shot }) => {
  await page.goto("/members/tokens", { waitUntil: "networkidle" })
  await expect(page.locator("main section li").first()).toBeVisible()
  await shot({ clip: "main" })
})
test.describe(() => {
  test.beforeEach(async ({ page }) => {
    await page.goto("/members/tokens", { waitUntil: "networkidle" })
    await page.locator('[data-slot="page-header"] [data-slot="button"]').click()
    await page.locator(`${drawer} input`).first().fill("deploy-shop")
    await page.locator(`${drawer} input[type="search"]`).fill("shop")
    await page.locator(`${drawer} ul [data-slot="select-trigger"]`).first().click()
    // No access is first, then Developer.
    await page.locator('[role="option"]:visible').nth(1).click()
  })
  test("api-token-create", async ({ page, shot }) => {
    await expect(page.locator('[role="option"]:visible')).toHaveCount(0)
    await shot({ clip: drawer })
  })
  test("api-token-shown", async ({ page, shot }) => {
    await advanceDrawer(page)
    await expect(page.locator(`${drawer} button:text-is("YAML")`)).toBeVisible()
    await advanceDrawer(page)
    await expect(page.locator(`${drawer} pre`)).toBeVisible()
    await shot({ clip: drawer })
  })
})
test("members-reset", async ({ page, shot }) => {
  await page.goto("/members", { waitUntil: "networkidle" })
  await page.locator("main button", { hasText: "Carol Lin" }).click()
  await page
    .locator(drawer)
    .getByRole("button", { name: /^(Reset sign-in|重設登入|重置登录)$/ })
    .click()
  // It opens over the drawer.
  await shot({ clip: `${dialog}[data-nested]` })
})
test.describe(() => {
  test.beforeEach(async ({ page }) => {
    await page.goto("/members", { waitUntil: "networkidle" })
    await page.locator('[data-slot="page-header"] [data-slot="button"]').click()
    await page.locator(`${drawer} input[translate="no"]`).fill("erin")
    // No access is first, then Developer and Viewer.
    for (const [project, role] of [
      ["blog", 2],
      ["shop", 1],
    ] as const) {
      await page.locator(`${drawer} li`, { hasText: project }).getByRole("combobox").click()
      await page.locator('[role="option"]:visible').nth(role).click()
      await expect(page.locator('[role="option"]:visible')).toHaveCount(0)
    }
  })
  test("members-invite", async ({ page, shot }) => {
    await page
      .locator(drawer)
      .getByRole("textbox", { name: /^(Display name|顯示名稱|显示名称)/ })
      .fill("Erin Huang")
    await shot({ clip: drawer })
  })
  test("members-invite-review", async ({ page, shot }) => {
    await advanceDrawer(page)
    await expect(page.locator(`${drawer} button:text-is("YAML")`)).toBeVisible()
    await shot({ clip: drawer })
  })
  test.describe(() => {
    test.use({ fresh: true })
    test("members-invite-link", async ({ page, shot }) => {
      await advanceDrawer(page)
      await expect(page.locator(`${drawer} button:text-is("YAML")`)).toBeVisible()
      await advanceDrawer(page)
      await expect(page.locator(`${drawer} [data-slot="copy-input"]`)).toBeVisible()
      await shot({ clip: drawer, blank: `${drawer} [data-slot="copy-input"] input` })
    })
  })
})
// S3 destinations and cluster backups (docs/zh-TW/cluster/s3-destinations.mdx, backups.mdx).
test("s3-destination-add", async ({ page, shot }) => {
  await page.goto("/cluster/backups", { waitUntil: "networkidle" })
  await expect(page.locator("#s3-destinations")).toBeVisible()
  await page.locator("#s3-destinations button").click()
  const inputs = page.locator(`${drawer} form input`)
  await inputs.nth(0).fill("b2-archive")
  await inputs.nth(1).fill("https://s3.us-west-004.backblazeb2.com")
  await inputs.nth(2).fill("acme-archive")
  await inputs.nth(3).fill("zeabur")
  await inputs.nth(4).fill("us-west-004")
  await inputs.nth(5).fill("004a1b2c3d4e5f6000000000a")
  await inputs.nth(6).fill("K004demo-secret-key")
  await shot({ clip: drawer })
})
const edit = /^(Edit|編輯|编辑)$/
test("s3-destination-keys", async ({ page, shot }) => {
  await page.goto("/cluster/backups", { waitUntil: "networkidle" })
  const row = page.getByRole("listitem").filter({ hasText: "r2-backups" })
  await row.getByRole("button", { name: edit }).click()
  const form = page.locator(drawer)
  await form
    .getByLabel(/^(Access key ID|存取金鑰 ID|访问密钥 ID)$/)
    .fill("7d1f0c9e2b4a6c8e0f1a3b5c7d9e1f20")
  await form
    .getByLabel(/^(Secret access key|私密存取金鑰|私密访问密钥)$/)
    .fill("demo-new-secret-key")
  await advanceDrawer(page)
  await expect(page.locator(`${dialog} button:text-is("YAML")`)).toBeVisible()
  await shot({ clip: dialog })
})
async function editBackup(page: Page, label: RegExp) {
  await page.goto("/cluster/backups", { waitUntil: "networkidle" })
  const row = page.getByRole("listitem").filter({ hasText: label })
  await row.getByRole("button", { name: edit }).click()
  await expect(page.locator(`${drawer} form`)).toBeVisible()
}
const locationLabel = /Where backups go|備份存放位置|备份存放位置/
test("backup-location-form", async ({ page, shot }) => {
  await editBackup(page, locationLabel)
  await page.locator(drawer).getByRole("combobox").click()
  await page.getByRole("option", { name: /r2-backups/ }).click()
  await shot({ clip: drawer })
})
test("backup-location", async ({ page, shot }) => {
  await editBackup(page, locationLabel)
  const details = `${drawer} [data-slot="card"]:has(dl)`
  await expect(page.locator(details)).toBeVisible()
  await shot({ clip: details })
})
test("backup-schedule-form", async ({ page, shot }) => {
  await editBackup(page, /^(Schedule|排程|定时)/)
  await shot({ clip: drawer })
})
test("backup-list", async ({ page, shot }) => {
  await page.goto("/cluster/backups", { waitUntil: "networkidle" })
  await expect(page.locator("#backup-history li").first()).toBeVisible()
  await shot({ clip: "#backup-history" })
})
async function restoreFromBackup(page: Page, project: "shop" | "wiki") {
  await page.goto("/cluster/backups", { waitUntil: "networkidle" })
  const history = page.locator("#backup-history")
  await history.locator('[data-slot="collapsible-trigger"]').click()
  await history.locator('li button[aria-haspopup="menu"]').last().click()
  await page
    .getByRole("menuitem", { name: /^(Restore from this backup|從這份備份還原|从这份备份还原)$/ })
    .click()
  const form = page.locator(drawer)
  await form.getByRole("combobox").first().click()
  const name = project === "shop" ? /^shop$/ : /^wiki( \(deleted\)|（已刪除）|（已删除）)$/
  await page.getByRole("option", { name }).click()
  await expect(form.getByRole("combobox").first()).toContainText(name)
  await expect(form.getByRole("textbox")).toHaveCount(project === "shop" ? 1 : 0)
  const start = form.getByRole("button", { name: /^(Start restore|開始還原|开始还原)$/ })
  await expect(start).toBeEnabled()
  return start
}
test("backup-restore", async ({ page, shot }) => {
  await restoreFromBackup(page, "shop")
  await shot({ clip: drawer })
})
test("backup-restore-deleted", async ({ page, shot }) => {
  await restoreFromBackup(page, "wiki")
  await shot({ clip: drawer })
})
test("backup-restore-plan", async ({ page, shot }) => {
  const start = await restoreFromBackup(page, "shop")
  await start.click()
  await expect(page.locator(`${dialog} button:text-is("YAML")`)).toBeVisible()
  await shot({ clip: dialog })
})
test("backup-attach", async ({ page, shot }) => {
  await page.goto("/cluster/backups", { waitUntil: "networkidle" })
  const restored = page.getByRole("region", { name: /^(Restore|還原|还原)$/ })
  await expect(restored).toBeVisible()
  await restored.getByTestId("attach-domains").click()
  await expect(page.locator(`${dialog} button:text-is("YAML")`)).toBeVisible()
  await shot({ clip: dialog })
})
// The certificate and redirect panels of one domain (docs/zh-TW/configure/domains.mdx).
const domainPage = "/projects/shop/services/Deployment/web?tab=networking&domain=shop.example.com"
/** Open the panel of one of the domain's settings from its row. */
const openSetting = async (page: Page, setting: string) => {
  await page.goto(domainPage, { waitUntil: "networkidle" })
  await page.getByTestId(`domain-${setting}`).click()
  await expect(page.locator(drawer)).toBeVisible()
}
/** Turn maintenance mode on and open the review of the change. */
const reviewMaintenance = async (page: Page) => {
  await openSetting(page, "maintenance")
  await expect(page.locator(`${drawer} textarea`)).toBeVisible()
  await advanceDrawer(page)
  await page.locator('[data-slot="draft-bar"] button:last-child').click()
}
test("domain-cert", async ({ page, shot }) => {
  await openSetting(page, "certificate")
  await shot({ clip: drawer })
})
test("domain-access", async ({ page, shot }) => {
  await openSetting(page, "redirect")
  await shot({ clip: drawer })
})
// Maintenance mode of one domain (docs/zh-TW/configure/maintenance.mdx).
test("domain-pages-open", async ({ page, shot }) => {
  await page.goto(domainPage, { waitUntil: "networkidle" })
  await expect(page.getByTestId("domain-maintenance")).toBeEnabled()
  await shot({ clip: section("domain-pages") })
})
test("domain-pages-maintenance", async ({ page, shot }) => {
  await openSetting(page, "maintenance")
  await page.getByTestId("page-as-text").click()
  await expect(page.locator(`${drawer} figure`)).toBeVisible()
  await shot({ clip: drawer })
})
test("domain-pages-review", async ({ page, shot }) => {
  await reviewMaintenance(page)
  await expect(page.locator(`${dialog}:has-text("shop.example.com")`)).toBeVisible()
  await shot({ clip: dialog })
})
test.describe(() => {
  test.use({ fresh: true })
  test("domain-maintenance-on", async ({ page, shot }) => {
    await reviewMaintenance(page)
    await expect(page.locator(`${dialog} button:text-is("YAML")`)).toBeVisible()
    await page.locator(`${dialog} > div:last-child button:last-child`).click()
    await expect(page.locator(dialog)).toBeHidden()
    await page.goto("/projects/shop/services/Deployment/web?tab=networking", {
      waitUntil: "networkidle",
    })
    await expect(page.locator('[data-testid="in-maintenance"]')).toBeVisible()
    await shot({ clip: section("net-public") })
  })
})
// First project and an image (docs/zh-TW/get-started/first-project.mdx, deploy/image.mdx).
test("project-new", async ({ page, shot }) => {
  await page.goto("/projects", { waitUntil: "networkidle" })
  await expect(page.locator('[data-testid="new-project"]')).toBeVisible()
  await page.locator('[data-testid="new-project"]').click()
  await page.locator('[data-slot="dialog-content"] input').first().fill("hello")
  await shot({ clip: '[data-slot="dialog-content"]' })
})
// A project's settings (docs/zh-TW/configure/projects.mdx) and reading a config file or secret
// (variables.mdx).
test("project-details", async ({ page, shot }) => {
  await page.goto("/projects/shop/settings", { waitUntil: "networkidle" })
  await page.locator('main button[data-slot="button"]').first().click()
  await expect(page.locator(`${drawer} textarea`)).toBeVisible()
  await shot({ clip: drawer })
})
test("project-network", async ({ page, shot }) => {
  await page.goto("/projects/shop/settings", { waitUntil: "networkidle" })
  const advanced = page.getByRole("region", { name: /^(Advanced|進階|高级)$/ })
  await expect(
    advanced.getByText(/^(Connections from other projects|來自其他專案的連線|来自其他项目的连接)$/),
  ).toBeVisible()
  await shot({ clip: section((await advanced.getAttribute("aria-labelledby"))!) })
})
test("shared-variables-use", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=variables", {
    waitUntil: "networkidle",
  })
  await page.getByRole("button", { name: /^(More options|更多選項|更多选项)$/ }).click()
  await page.locator('[data-testid="use-shared"]').click()
  await expect(page.locator(drawer)).toBeVisible()
  await shot({ clip: drawer })
})
test("image-form", async ({ page, shot }) => {
  await page.goto("/projects/edge/create/image", { waitUntil: "networkidle" })
  const fields = page.locator("main form input")
  await fields.first().fill("docker.io/nginxinc/nginx-unprivileged:1.30.5-alpine-slim")
  await fields.nth(2).fill("web")
  await expect(page.locator('main form input[value$="apps.example.com"]')).toBeVisible()
  await shot({ clip: "main" })
})
// Git (docs/zh-TW/deploy/git.mdx); Keel makes Deploy from Git available.
test.describe(() => {
  test.use({ demo: { ZEABUR_DEMO_KEEL: "1" } })
  test("git-form", async ({ page, shot }) => {
    await page.goto("/projects/edge/create/git", { waitUntil: "networkidle" })
    const fields = page.locator("main form input")
    await fields.first().fill("https://github.com/acme/web")
    await fields.nth(2).fill("web")
    await expect(page.locator('main form input[value$="apps.example.com"]')).toBeVisible()
    await shot({ clip: "main" })
  })
})
test.describe(() => {
  test.use({ demo: { ZEABUR_DEMO_KEEL: "1", ZEABUR_DEMO_GITHUB: "installed" } })
  test("git-github", async ({ page, shot }) => {
    await page.goto("/projects/shop/create/git", { waitUntil: "networkidle" })
    await page.locator('main form [data-slot="combobox-input"]').click()
    await page.locator('[data-slot="combobox-item"]').first().click()
    await expect(page.locator('main form input[placeholder="main"]')).toBeVisible()
    await shot({ clip: "main" })
  })
})
// Compose (docs/zh-TW/deploy/compose.mdx).
test("compose-services", async ({ page, shot }) => {
  await page.goto("/projects/edge/create/compose", { waitUntil: "networkidle" })
  await page
    .locator("main form textarea")
    .fill(
      'services:\n  web:\n    image: ghcr.io/acme/web:1.4\n    ports: ["3000:3000"]\n    environment:\n      DATABASE_URL: postgres://app:secret@db:5432/app\n    depends_on: [db]\n  db:\n    image: postgres:17\n    environment:\n      POSTGRES_USER: app\n      POSTGRES_PASSWORD: secret\n      POSTGRES_DB: app\n    volumes: [pgdata:/var/lib/postgresql/data]\nvolumes:\n  pgdata: {}\n',
    )
  const services = 'main form section[data-slot="section"]:has([data-slot="card-row"])'
  await expect(page.locator(`${services} [data-slot="card-row"]`)).toHaveCount(2)
  await shot({ clip: services })
})
// Databases and object storage (docs/zh-TW/deploy/databases.mdx, object-storage.mdx).
test("database-form", async ({ page, shot }) => {
  await page.goto("/projects/shop/create/postgresql", { waitUntil: "networkidle" })
  await page.locator('main form [data-slot="checkbox"]').nth(3).click()
  await shot({ clip: "main" })
})
test("object-storage-form", async ({ page, shot }) => {
  await page.goto("/projects/shop/create/objectStorage", { waitUntil: "networkidle" })
  await page.locator('main form [data-slot="checkbox"]').nth(3).click()
  await shot({ clip: "main" })
})
test("object-storage-key", async ({ page, shot }) => {
  await page.goto("/projects/lab/object-storage/files?tab=connection", {
    waitUntil: "networkidle",
  })
  const keys = page.locator(section("s3-keys"))
  await expect(keys.locator("li").first()).toBeVisible()
  await keys.locator(":scope > header button").click()
  await page.locator(`${drawer} input`).first().fill("backup")
  await page.locator(`${drawer} [role="combobox"]`).last().click()
  await page.locator('[role="option"]').last().click()
  await shot({ clip: drawer })
})
// A service's settings (docs/zh-TW/deploy/cron-jobs.mdx, configure/variables.mdx, volumes.mdx, domains.mdx).
test("cron-job-form", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=settings", {
    waitUntil: "networkidle",
  })
  await expect(page.locator("#tasks button")).toBeVisible()
  await page.locator("#tasks button").click()
  const form = page.locator(drawer)
  await form.getByPlaceholder("npm run cleanup").fill("npm run cleanup")
  await form.getByPlaceholder("Etc/UTC").fill("Asia/Taipei")
  await form.getByRole("textbox", { name: /^(Name|名稱|名称)$/ }).fill("nightly-cleanup")
  await shot({ clip: drawer })
})
test("variables-edit", async ({ page, shot }) => {
  await addVariable(page, "CACHE_TTL", "300")
  await shot({ clip: 'main [data-slot="tabs-content"]' })
})
test("variables-secret", async ({ page, shot }) => {
  await addVariable(page, "STRIPE_SECRET_KEY", "sk_test_example")
  await page.locator('main [data-slot="tabs-content"] li:has(input) button').click()
  await page
    .getByRole("button", { name: /STRIPE_SECRET_KEY( 的動作| 的操作)$|^Actions for STRIPE/ })
    .click()
  await page
    .getByRole("menuitem", { name: /^(Move to a secret|移到機密變數|移到机密变量)$/ })
    .click()
  const dialog = page.locator('[data-slot="dialog-content"]')
  await dialog.getByRole("combobox").click()
  await page.getByRole("option", { name: /^(New secret|新的機密變數|新的机密变量)$/ }).click()
  await expect(dialog.getByRole("textbox").first()).toHaveValue("web-env")
  await shot({ clip: '[data-slot="dialog-content"]' })
})
test("variables-review", async ({ page, shot }) => {
  await changeNodeEnv(page)
  await page.locator('[data-slot="draft-bar"] button:last-child').click()
  await expect(page.locator('[data-slot="dialog-content"] [role="group"]')).toBeVisible()
  await shot({ clip: '[data-slot="dialog-content"]' })
})
test("volume-add", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=settings", {
    waitUntil: "networkidle",
  })
  await page.locator("#storage button").first().click()
  await page.locator(`${drawer} input`).first().fill("/data")
  await page.locator(`${drawer} [role=radio]`).first().click()
  await shot({ clip: drawer })
})
test("domain-add", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=networking", {
    waitUntil: "networkidle",
  })
  await expect(page.locator(`${section("net-public")} > header button`)).toBeVisible()
  await page.locator(`${section("net-public")} > header button`).click()
  await page.locator("[role=dialog] form input").first().fill("app.example.com")
  await shot({ clip: dialog })
})
test("domain-review", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=networking", {
    waitUntil: "networkidle",
  })
  await expect(page.locator(`${section("net-public")} > header button`)).toBeVisible()
  await page.locator(`${section("net-public")} > header button`).click()
  await page.locator("[role=dialog] form input").first().fill("app.example.com")
  await page.locator('[role=dialog] form button[type="submit"]').click()
  await page.locator('[data-slot="draft-bar"] button:last-child').click()
  await expect(page.locator('[data-slot="dialog-content"] button:text-is("YAML")')).toBeVisible()
  await shot({ clip: '[data-slot="dialog-content"]' })
})

// Feature pages: what the reader chooses or checks (forms, review dialogs, results).
// Deploy from an app template (docs/zh-TW/deploy/templates.mdx).
test("template-list", async ({ page, shot }) => {
  await page.goto("/projects/shop/create", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await page.locator('main input[type="search"]').fill("n8n")
  await expect(page.locator('[data-testid="template-n8n-sqlite"]')).toBeVisible()
  await shot({ clip: "main" })
})
test("template-form", async ({ page, shot }) => {
  await page.goto("/projects/shop/create/template/miniflux", { waitUntil: "networkidle" })
  await expect(page.locator('main form button[type="submit"]')).toBeVisible()
  await shot({ clip: "main" })
})
// Upload a folder (docs/zh-TW/deploy/upload.mdx); Keel makes it available.
test.describe(() => {
  test.use({ demo: { ZEABUR_DEMO_KEEL: "1" } })
  test("upload-form", async ({ page, shot }) => {
    await page.goto("/projects/shop/create/upload", { waitUntil: "networkidle" })
    await expect(page.locator("main form button").first()).toBeVisible()
    await shot({ clip: "main" })
  })
})
// Automatic image updates (docs/zh-TW/configure/image-updates.mdx): db runs postgres:18.
async function pickOption(page: Page, select: Locator, index: number) {
  await select.click()
  await page.locator('[role="option"]:visible').nth(index).click()
  await expect(page.locator('[role="option"]:visible')).toHaveCount(0)
}
async function pickImageUpdates(page: Page) {
  await page.goto("/projects/shop/services/StatefulSet/db?tab=settings", {
    waitUntil: "networkidle",
  })
  const selects = page.locator('#updates [data-slot="select-trigger"]')
  await expect(selects.first()).toBeEnabled()
  // Off, Patch releases only, Patch and minor releases, …
  await pickOption(page, selects.nth(0), 2)
  // As soon as found, Every day, Once a week.
  await pickOption(page, selects.nth(1), 2)
}
async function reviewDraft(page: Page) {
  await page.locator('[data-slot="draft-bar"] button:last-child').click()
  await expect(page.locator('[data-slot="dialog-content"] button:text-is("YAML")')).toBeVisible()
}
test.describe(() => {
  test.use({ demo: { ZEABUR_DEMO_KEEL: "1" } })
  test("image-updates", async ({ page, shot }) => {
    await pickImageUpdates(page)
    await shot({ clip: settingsGroup("updates") })
  })
  test("image-updates-review", async ({ page, shot }) => {
    await pickImageUpdates(page)
    await reviewDraft(page)
    await shot({ clip: '[data-slot="dialog-content"]' })
  })
})
test.describe(() => {
  test.use({ demo: { ZEABUR_DEMO_KEEL: "1" }, fresh: true })
  test("image-updates-off-review", async ({ page, shot }) => {
    await pickImageUpdates(page)
    await reviewDraft(page)
    await page.locator(`${dialog} > div:last-child button:last-child`).click()
    await expect(page.locator('[data-slot="dialog-content"]')).toHaveCount(0)
    await page.reload({ waitUntil: "networkidle" })
    const policy = page.locator('#updates [data-slot="select-trigger"]').first()
    await expect(policy).toBeEnabled()
    await pickOption(page, policy, 0)
    await reviewDraft(page)
    await shot({ clip: '[data-slot="dialog-content"]' })
  })
})
// A service's resources, probes, security, releases, logs and terminal (docs/zh-TW/configure/service-settings.mdx, restart-rollback.mdx, logs-terminal.mdx).
test("service-compute", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=settings", {
    waitUntil: "networkidle",
  })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: settingsGroup("compute") })
})
test("compute-review", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=settings", {
    waitUntil: "networkidle",
  })
  await expect(page.locator("#compute input").first()).toBeVisible()
  await page.locator("#compute input").first().fill("3")
  await page.locator('[data-slot="draft-bar"] button:last-child').click()
  await expect(page.locator('[data-slot="dialog-content"] [role="group"]')).toBeVisible()
  await shot({ clip: '[data-slot="dialog-content"]' })
})
test("service-health", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=settings", {
    waitUntil: "networkidle",
  })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: settingsGroup("health-checks") })
})
test("service-security", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=settings", {
    waitUntil: "networkidle",
  })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: settingsGroup("security") })
})
// Group services in the sidebar (docs/zh-TW/configure/service-settings.mdx).
const groupRegion = (page: Page, name: string) =>
  page.locator(dialog).getByRole("region", { name, exact: true })
const groupRow = (page: Page, name: string) =>
  page.locator(
    `${dialog} [aria-roledescription="draggable"]:has([translate="no"]:text-is("${name}"))`,
  )
async function newGroup(page: Page, name: string) {
  await page.goto("/projects/shop", { waitUntil: "networkidle" })
  await page.locator('[data-testid="group-services"]').click()
  await page.locator(`${dialog} [data-testid="group-new"]`).click()
  await page.locator(`${dialog} form input`).fill(name)
  await page.locator(`${dialog} form button[type="submit"]`).click()
  await expect(groupRegion(page, name)).toBeVisible()
}
async function dragInto(page: Page, name: string, group: string) {
  const from = (await groupRow(page, name).boundingBox())!
  const to = (await groupRegion(page, group).boundingBox())!
  await page.mouse.move(from.x + 24, from.y + from.height / 2)
  await page.mouse.down()
  await page.mouse.move(from.x + 24, from.y + from.height / 2 + 12, { steps: 4 })
  await page.mouse.move(from.x + 24, to.y + to.height / 2, { steps: 8 })
  await page.mouse.up()
  const section = groupRegion(page, group)
  await expect(section.locator(`[translate="no"]:text-is("${name}")`)).toBeVisible()
}
test("service-groups", async ({ page, shot }) => {
  await newGroup(page, "storefront")
  await dragInto(page, "api", "storefront")
  await dragInto(page, "web", "storefront")
  await shot({ clip: dialog })
})
test.describe(() => {
  test.use({ fresh: true })
  test("service-groups-sidebar", async ({ page, shot }) => {
    await newGroup(page, "storefront")
    await dragInto(page, "api", "storefront")
    await dragInto(page, "web", "storefront")
    // dnd-kit stops every click for 50 ms after a pointer drag ends; nothing on the page shows it.
    await page.waitForTimeout(100)
    await page.locator(`${dialog} > div:last-child button:last-child`).click()
    await expect(page.locator(`${dialog} button:text-is("YAML")`)).toBeVisible()
    await page.locator(`${dialog} > div:last-child button:last-child`).click()
    const services = '[data-slot="sidebar-section"]:has([data-testid="group-services"])'
    await expect(page.locator(`${services} [translate="no"]:text-is("storefront")`)).toBeVisible()
    await expect(page.locator(dialog)).toHaveCount(0)
    await shot({ clip: services })
  })
})
test("restart-review", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await page
    .locator("main header")
    .getByRole("button", { name: /^(Restart|重新啟動|重启)$/ })
    .click()
  await expect(page.locator('[data-slot="dialog-content"] button:text-is("YAML")')).toBeVisible()
  await shot({ clip: '[data-slot="dialog-content"]' })
})
test("release-compare", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=deployments", {
    waitUntil: "networkidle",
  })
  await expect(page.locator("main h1")).toBeVisible()
  const release = `${section("deployments")} li:last-child`
  const compare = page.locator(release).getByRole("button", { name: /^(Compare|比較|比较)$/ })
  await compare.click()
  await expect(compare).toHaveAttribute("aria-expanded", "true")
  await shot({ clip: release })
})
test("rollback-review", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=deployments", {
    waitUntil: "networkidle",
  })
  await expect(page.locator("main h1")).toBeVisible()
  await page
    .locator(`${section("deployments")} li:last-child`)
    .getByRole("button", { name: /^(Roll back to this version|回滾到這個版本|回滚到这个版本)$/ })
    .click()
  await expect(page.locator('[data-slot="dialog-content"] button:text-is("YAML")')).toBeVisible()
  await shot({ clip: '[data-slot="dialog-content"]' })
})
test("service-logs", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=logs", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: "main" })
})
test("service-requests", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=logs&source=requests&status=5xx", {
    waitUntil: "networkidle",
  })
  const request = page
    .getByRole("list", { name: /^(Requests|請求|请求)$/ })
    .getByRole("listitem")
    .first()
    .locator("button[aria-expanded]")
  await request.click()
  await expect(request).toHaveAttribute("aria-expanded", "true")
  await shot({ clip: "main" })
})
test("service-usage", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=usage", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: "main" })
})
async function openTerminal(page: Page) {
  await page.locator("main header button[aria-haspopup=dialog]").first().click()
  await page
    .locator("[role=dialog] li")
    .first()
    .locator("button:not([aria-haspopup])")
    .first()
    .click()
}
test("terminal-connected", async ({ page, shot }) => {
  await page.goto("/projects/lab/services/Deployment/talker", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await openTerminal(page)
  await expect(page.locator("#dock .xterm")).toBeVisible()
  await page.keyboard.press("l")
  await page.keyboard.press("s")
  await page.keyboard.press("Enter")
  await shot({ clip: "body" })
})
test("terminal-no-shell", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/error-pages", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await openTerminal(page)
  await expect(
    page.locator("#dock button[data-slot=button]:not([aria-label])").first(),
  ).toBeVisible()
  await shot({ clip: "#dock" })
})
// YAML objects (docs/zh-TW/configure/objects-yaml.mdx).
test("objects-map", async ({ page, shot }) => {
  await page.goto("/projects/shop/objects?of=apps/Deployment/api", { waitUntil: "networkidle" })
  await expect(page.locator(".cm-content")).toBeVisible()
  await expect(page.locator("main footer")).toContainText("spec.")
  await shot({ clip: "main" })
})
test("objects-edit", async ({ page, shot }) => {
  const object = "apps/v1/deployments/api"
  await page.goto(`/projects/shop/objects?of=apps/Deployment/api&object=${object}`, {
    waitUntil: "networkidle",
  })
  await page.locator('.cm-content :text("replicas")').first().click()
  await page.keyboard.press("End")
  await page.keyboard.press("Enter")
  await page.keyboard.type("minReadySecond: 5")
  await page.keyboard.press("Escape")
  await expect(page.locator("main footer")).toContainText("minReadySeconds")
  await shot({ clip: "main" })
})
test("objects-create", async ({ page, shot }) => {
  await page.goto("/projects/shop/create/yaml", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await page
    .locator(".cm-content")
    .fill(
      "apiVersion: v1\nkind: ConfigMap\nmetadata:\n  name: hello-config\ndata:\n  MESSAGE: hello\n---\napiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: hello\n  labels:\n    app.kubernetes.io/name: hello\nspec:\n  replicas: 1\n  selector:\n    matchLabels:\n      app.kubernetes.io/name: hello\n  template:\n    metadata:\n      labels:\n        app.kubernetes.io/name: hello\n    spec:\n      automountServiceAccountToken: false\n      securityContext:\n        seccompProfile:\n          type: RuntimeDefault\n      containers:\n        - name: hello\n          image: nginxinc/nginx-unprivileged:1.29\n          ports:\n            - containerPort: 8080\n          envFrom:\n            - configMapRef:\n                name: hello-config\n          securityContext:\n            allowPrivilegeEscalation: false\n---\napiVersion: v1\nkind: Service\nmetadata:\n  name: hello\n  labels:\n    app.kubernetes.io/name: hello\nspec:\n  selector:\n    app.kubernetes.io/name: hello\n  ports:\n    - name: http\n      port: 8080\n      targetPort: 8080\n",
    )
  await shot({ clip: "main" })
})
test("objects-create-review", async ({ page, shot }) => {
  await page.goto("/projects/shop/create/yaml", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await page
    .locator(".cm-content")
    .fill(
      "apiVersion: v1\nkind: ConfigMap\nmetadata:\n  name: hello-config\ndata:\n  MESSAGE: hello\n---\napiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: hello\n  labels:\n    app.kubernetes.io/name: hello\nspec:\n  replicas: 1\n  selector:\n    matchLabels:\n      app.kubernetes.io/name: hello\n  template:\n    metadata:\n      labels:\n        app.kubernetes.io/name: hello\n    spec:\n      automountServiceAccountToken: false\n      securityContext:\n        seccompProfile:\n          type: RuntimeDefault\n      containers:\n        - name: hello\n          image: nginxinc/nginx-unprivileged:1.29\n          ports:\n            - containerPort: 8080\n          envFrom:\n            - configMapRef:\n                name: hello-config\n          securityContext:\n            allowPrivilegeEscalation: false\n---\napiVersion: v1\nkind: Service\nmetadata:\n  name: hello\n  labels:\n    app.kubernetes.io/name: hello\nspec:\n  selector:\n    app.kubernetes.io/name: hello\n  ports:\n    - name: http\n      port: 8080\n      targetPort: 8080\n",
    )
  await page.locator('xpath=(//main//button[@data-slot="button"])[last()]').click()
  await expect(page.locator('[data-slot="dialog-content"] button:text-is("YAML")')).toBeVisible()
  await shot({ clip: '[data-slot="dialog-content"]' })
})
// DNS, IP allow lists and deleting a project (docs/zh-TW/configure/dns.mdx, ip-limits.mdx, delete-project.mdx).
test("cluster-domains", async ({ page, shot }) => {
  await page.goto("/cluster/settings#cluster-domains", { waitUntil: "networkidle" })
  await page.locator("#cluster-domains button").click()
  await expect(page.locator('[role="dialog"] dl')).toBeVisible()
  await shot({ clip: '[role="dialog"]' })
})
test("ip-limit-form", async ({ page, shot }) => {
  await openSetting(page, "ipAllow")
  await page.locator(`${drawer} [role="radio"]`).last().click()
  // A pasted list becomes a field for each address.
  await page
    .locator(`${drawer} input[placeholder="203.0.113.0/24"]`)
    .first()
    .fill("203.0.113.0/24 2001:db8::/32")
  await shot({ clip: drawer })
})
test("ip-limit-out-review", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=networking", {
    waitUntil: "networkidle",
  })
  await expect(page.locator("main h1")).toBeVisible()
  await page.locator('[data-testid="reach-add"]').click()
  await page.locator('[data-testid="limit-out"]').click()
  await expect(page.locator(drawer)).toBeVisible()
  await page.locator(`${drawer} [data-slot="switch"]`).first().click()
  await page.locator(`${drawer} textarea`).fill("203.0.113.10\n198.51.100.0/24")
  await advanceDrawer(page)
  await expect(page.locator(`${drawer} button:text-is("YAML")`)).toBeVisible()
  await shot({ clip: drawer })
})
test("project-delete-review", async ({ page, shot }) => {
  await page.goto("/projects/blog/settings", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await page.locator('xpath=(//main//button[@data-slot="button"])[last()]').click()
  await expect(page.locator('[data-slot="dialog-content"]')).toBeVisible()
  await page.locator('[data-slot="dialog-content"] input').first().fill("blog")
  await shot({ clip: '[data-slot="dialog-content"]' })
})
test.describe(() => {
  test.use({ demo: { ZEABUR_DEMO_DELETING: "1" } })
  test("project-deleting-held", async ({ page, shot }) => {
    await page.goto("/projects/archive", { waitUntil: "networkidle" })
    await expect(page.locator('main button[data-slot="button"]')).toBeVisible()
    await shot({ clip: "main", until: 'section[aria-labelledby="deleting-held"]' })
  })
  test("project-force-delete-review", async ({ page, shot }) => {
    await page.goto("/projects/archive", { waitUntil: "networkidle" })
    await page.locator('main button[data-slot="button"]').click()
    await expect(page.locator('[data-slot="dialog-content"] button:text-is("YAML")')).toBeVisible()
    await page.locator('[data-slot="dialog-content"] input').first().fill("archive")
    await shot({ clip: '[data-slot="dialog-content"]' })
  })
})
// Cluster settings and diagnosis (docs/zh-TW/cluster/settings.mdx, diagnosis.mdx).
test("cluster-settings", async ({ page, shot }) => {
  await page.goto("/cluster/settings", { waitUntil: "networkidle" })
  await expect(page.locator("#cluster-domains")).toBeVisible()
  await shot({ clip: "main", until: "#cluster-public-addresses" })
})
test("home-problems", async ({ page, shot }) => {
  await page.goto("/", { waitUntil: "networkidle" })
  const problems =
    'main section:is([aria-label="Needs attention"], [aria-label="需要處理"], [aria-label="需要处理"])'
  await expect(page.locator(problems).getByRole("listitem").first()).toBeVisible()
  await expect(page.locator("#home-projects")).toBeVisible()
  await shot({ clip: "main", until: problems })
})
test("service-problem", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/worker", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: "main" })
})
test("service-connectivity", async ({ page, shot }) => {
  await page.goto("/projects/lab/services/Deployment/talker", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: "main" })
})
test("cluster-attention", async ({ page, shot }) => {
  await page.goto("/cluster", { waitUntil: "networkidle" })
  await expect(page.locator("#cluster-attention")).toBeVisible()
  await shot({ clip: "#cluster-attention" })
})
// GitHub App, made by the demo's fake GitHub (docs/zh-TW/cluster/github-app.mdx); `installed` also installs it.
test.describe(() => {
  test.use({ demo: { ZEABUR_DEMO_GITHUB: "1" } })
  test("github-app-create", async ({ page, shot }) => {
    await page.goto("/cluster/settings#github-app", { waitUntil: "networkidle" })
    await expect(page.locator("#github-app")).toBeVisible()
    await page.locator("#github-app button").first().click()
    await shot({ clip: '[role="dialog"]' })
  })
})
test.describe(() => {
  test.use({ demo: { ZEABUR_DEMO_GITHUB: "installed" } })
  test("github-app-installed", async ({ page, shot }) => {
    await page.goto("/cluster/settings#github-app", { waitUntil: "networkidle" })
    await expect(page.locator("#github-app")).toBeVisible()
    await shot({ clip: "#github-app" })
  })
})
test.describe(() => {
  test.use({ demo: { ZEABUR_DEMO_GITHUB: "installed" } })
  test("github-app-grant", async ({ page, shot }) => {
    await page.goto("/cluster/settings#github-app", { waitUntil: "networkidle" })
    await expect(page.locator("#github-app")).toBeVisible()
    await page.locator("#github-app button").first().click()
    await shot({ clip: '[role="dialog"]' })
  })
})
// External Secrets (docs/zh-TW/cluster/external-secrets.mdx): the demo's ExternalSecret `db`, synced from OpenBao.
test("external-secret-synced", async ({ page, shot }) => {
  const secret = "external-secrets.io/v1/externalsecrets/db"
  await page.goto(`/projects/shop/objects?object=${secret}`, { waitUntil: "networkidle" })
  await expect(page.locator(".cm-content")).toBeVisible()
  await page.locator('main button[aria-haspopup="menu"]').last().click()
  await page.locator('[role="menuitem"]').first().click()
  await expect(page.locator('[role="dialog"]')).toBeVisible()
  await shot({ clip: '[role="dialog"]' })
})
// The landing page at oss.zeabur.com.
test("project", async ({ page, shot }) => {
  await page.goto("/projects/shop", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: "main" })
})
test("diagnosis", async ({ page, shot }) => {
  await page.goto("/projects/shop/services/Deployment/worker", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: "main" })
})
test("database", async ({ page, shot }) => {
  await page.goto("/projects/shop/databases/postgresql/orders", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: "main" })
})
test("cluster", async ({ page, shot }) => {
  await page.goto("/cluster", { waitUntil: "networkidle" })
  await expect(page.locator("main h1")).toBeVisible()
  await shot({ clip: "main", until: "#cluster-nodes" })
})
// Change NODE_ENV, save, and open the technical details of the review.
test("change-review", async ({ page, shot }) => {
  await changeNodeEnv(page)
  await page.locator('[data-slot="draft-bar"] button[data-slot="button"]:last-child').click()
  await page.locator('[role="dialog"] button:text-is("YAML")').click()
  await expect(page.locator('[role="dialog"] pre, [role="dialog"] code').first()).toBeVisible()
  await shot({ clip: '[role="dialog"]' })
})

async function addVariable(page: Page, name: string, value: string) {
  await page.goto("/projects/shop/services/Deployment/web?tab=variables", {
    waitUntil: "networkidle",
  })
  await page.getByRole("button", { name: /^(Add variable|新增變數|添加变量)$/ }).click()
  const inputs = page.locator('main [data-slot="tabs-content"] li input')
  await inputs.first().fill(name)
  await inputs.nth(1).fill(value)
}

async function changeNodeEnv(page: Page) {
  await page.goto("/projects/shop/services/Deployment/web?tab=variables", {
    waitUntil: "networkidle",
  })
  await page.getByRole("button", { name: /^(Edit|編輯|编辑) NODE_ENV$/ }).click()
  await page.locator('main [data-slot="tabs-content"] li input').nth(1).fill("staging")
}
