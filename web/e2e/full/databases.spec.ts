import type { Page } from "@playwright/test"

import type { ObjectList, ProjectDocument } from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures.ts"
import { deployForm, invite, member, planAndApply, signInAdmin, toast } from "./members.ts"

// Databases by role: a Developer creates a database, backs it up to S3 and backs it up now; a
// Viewer of the same project sees it but cannot back it up or read its password.
// scripts/e2e-browser.sh sets, besides ZEABUR_E2E_URL and ZEABUR_E2E_NAMESPACE:
//
//   ZEABUR_E2E_DB_ADMIN_LINK   an invitation for `e2e-db-admin`, an admin account (`invite --admin`;
//                             links work once, so not the roles test's)
//   ZEABUR_E2E_S3_ENDPOINT     an S3 endpoint the cluster reaches, with the bucket `backups` and
//                             the keys below; set only when CloudNativePG runs in the cluster
//   ZEABUR_E2E_MONGODB         1 when the Percona Operator for MongoDB runs in the cluster too
//   ZEABUR_E2E_PG_VERSION      the PostgreSQL version to pick in the form; the default when empty
//   ZEABUR_E2E_DB_KEEP         1 keeps the databases afterwards, to look at them
//   ZEABUR_E2E_SERVICE         the Deployment each database is connected to
const env = (name: string, fallback = "") => process.env[name] ?? fallback
const keep = env("ZEABUR_E2E_DB_KEEP") === "1"
const adminLink = env("ZEABUR_E2E_DB_ADMIN_LINK")
const project = env("ZEABUR_E2E_NAMESPACE")
const s3 = env("ZEABUR_E2E_S3_ENDPOINT")
const mongodb = env("ZEABUR_E2E_MONGODB") === "1"
const pgVersion = env("ZEABUR_E2E_PG_VERSION")
const zeabur = env("ZEABUR_E2E_URL")
const service = env("ZEABUR_E2E_SERVICE", "talker")
const keys = {
  access: env("ZEABUR_E2E_S3_ACCESS_KEY", "testkey"),
  secret: env("ZEABUR_E2E_S3_SECRET_KEY", "testsecret123"),
}

test.skip(!s3, "CloudNativePG and a test S3 are not in this cluster")
// The test waits minutes for databases, never for a control.
test.use({ actionTimeout: 30_000 })

const suffix = Date.now().toString(36)
const postgres = `pg-${suffix}`
const mongo = `mongo-${suffix}`
// Names of the run's own, so a run that stopped halfway leaves nothing in the next one's way.
const prefix = `E2E_${suffix.toUpperCase()}`
const engines = [
  {
    engine: "PostgreSQL",
    path: "postgresql",
    name: postgres,
    kind: "Cluster",
    secret: `${postgres}-app`,
    // A name of the Developer's own; the companions follow it.
    variable: `${prefix}_DATABASE_URL`,
    variables: [`${prefix}_DATABASE_URL`],
    resource: { group: "postgresql.cnpg.io", version: "v1", resource: "clusters" },
    backup: {
      apiVersion: "postgresql.cnpg.io/v1",
      kind: "Backup",
      metadata: { name: `${postgres}-viewer` },
      spec: { cluster: { name: postgres } },
    },
  },
  ...(mongodb
    ? [
        {
          engine: "MongoDB",
          path: "mongodb",
          name: mongo,
          kind: "PerconaServerMongoDB",
          secret: `${mongo}-secrets`,
          variable: `${prefix}_MONGO_URL`,
          variables: [`${prefix}_MONGOPASSWORD`, `${prefix}_MONGO_URL`],
          resource: {
            group: "psmdb.percona.com",
            version: "v1",
            resource: "perconaservermongodbs",
          },
          backup: {
            apiVersion: "psmdb.percona.com/v1",
            kind: "PerconaServerMongoDBBackup",
            metadata: { name: `${mongo}-viewer` },
            spec: { clusterName: mongo, storageName: "backups" },
          },
        },
      ]
    : []),
]
const databasePage = (path: string, name: string) =>
  `/projects/${encodeURIComponent(project)}/databases/${path}/${name}`

/** The project's claims whose names start with `prefix`. */
async function claimsOf(page: Page, prefix: string): Promise<string[]> {
  const response = await page.request.get(
    `/api/v1/projects/${encodeURIComponent(project)}/objects?kinds=core/persistentvolumeclaims`,
  )
  expect(response.status()).toBe(200)
  const list = (await response.json()) as ObjectList
  return list.items
    .filter((k) => k.group === "" && k.resource === "persistentvolumeclaims")
    .flatMap((k) => k.items.map((i) => i.name))
    .filter((name) => name.startsWith(prefix))
}

/** Confirms the plan dialog titled `title` with its last button, which names the change. A
 * drawer's plan step loads first with only Close, so its Back (a dialog's Cancel) comes first. */
async function apply(page: Page, title: string) {
  const dialog = page.getByRole("dialog", { name: title })
  await expect(dialog.getByRole("button", { name: /^(Back|Cancel)$/ })).toBeVisible()
  await dialog.getByRole("button").last().click()
  await expect(dialog).toHaveCount(0)
  await expect(toast(page, "Applied")).toBeVisible({ timeout: 30_000 })
}

test("a Developer creates and backs up databases; a Viewer only sees them", async ({
  page,
  browser,
}) => {
  test.setTimeout(engines.length * 900_000)
  let developerLink = ""
  let viewerLink = ""

  await test.step("the admin invites a Developer and a Viewer of the project", async () => {
    await signInAdmin(page, adminLink)
    developerLink = await invite(page, "e2e-db-developer", [{ project, role: "developer" }])
    viewerLink = await invite(page, "e2e-db-viewer", [{ project, role: "viewer" }])
  })

  const developer = await member(browser, developerLink, "e2e-db-developer", zeabur)
  let restored = ""
  for (const db of engines) {
    await test.step(`the Developer creates ${db.engine} database ${db.name}`, async () => {
      await developer.goto(`/projects/${encodeURIComponent(project)}`)
      await developer.getByRole("main").getByRole("link", { name: "Create service" }).click()
      await developer.getByTestId(`add-${db.engine.toLowerCase()}-tile`).click()
      const form = developer.getByRole("main")
      await form.getByRole("textbox", { name: "Name", exact: true }).fill(db.name)
      if (db.engine === "PostgreSQL" && pgVersion) {
        await form.getByRole("combobox", { name: "Version" }).click()
        await developer.getByRole("option", { name: `PostgreSQL ${pgVersion}` }).click()
      }
      await form.getByRole("textbox", { name: "Storage" }).fill("1Gi")
      await expect(form.getByRole("region", { name: "Will be created" })).toContainText(
        "nothing takes over",
      )
      await deployForm(developer, "Create")

      await developer.goto(databasePage(db.path, db.name))
      await expect(developer.getByRole("heading", { level: 1, name: db.name })).toBeVisible()
      // The first run pulls the database image.
      await expect(developer.getByRole("region", { name: "Status" })).toContainText("Running", {
        timeout: 600_000,
      })
    })

    await test.step(`the Developer connects ${db.name} to ${service}`, async () => {
      await developer.getByRole("button", { name: "See connection details" }).click()
      const connect = developer.getByRole("region", { name: "Services that use it" })
      await connect.getByRole("button", { name: "Connect to a service" }).click()
      const drawer = developer.getByRole("dialog", { name: `Connect ${db.name} to services` })
      await drawer.getByRole("checkbox", { name: service }).click()
      await drawer.getByRole("textbox", { name: "Variable name" }).fill(db.variable)
      await expect(drawer).toContainText(db.variables.join(", "))
      await drawer.getByRole("button", { name: "Review changes", exact: true }).click()
      const title = `Connect ${db.name} to ${service}`
      // The plan is the drawer's second step; it names the restart and writes no password.
      const plan = developer.getByRole("dialog", { name: title })
      await expect(plan.getByRole("button", { name: "Back" })).toBeVisible()
      await expect(plan).toContainText(service)
      await apply(developer, title)
      await expect(connect).toContainText(db.variable, { timeout: 30_000 })

      await developer.goto(
        `/projects/${encodeURIComponent(project)}/services/Deployment/${service}?tab=variables`,
      )
      await expect(developer.getByRole("main")).toContainText(`From database ${db.name}`)
      // The new replicas start only once the Secret the variables read exists.
      await expect
        .poll(
          async () => {
            const answer = await developer.request.get(
              `/api/v1/projects/${encodeURIComponent(project)}`,
            )
            const body = (await answer.json()) as ProjectDocument
            const pods = body.services.find((s) => s.name === service)?.pods ?? []
            // Old replicas leave once the new ones are ready; a new one stuck on the Secret stays.
            return pods.length > 0 && pods.every((pod) => pod.ready)
          },
          { timeout: 180_000 },
        )
        .toBe(true)
      await developer.goto(databasePage(db.path, db.name))
    })

    await test.step(`the Developer reads ${db.name} as YAML and has a terminal`, async () => {
      await developer.locator("main header").first().getByRole("button", { name: "More" }).click()
      await expect(developer.getByRole("menuitem", { name: "Terminal", exact: true })).toBeEnabled()
      await developer.keyboard.press("Escape")
      await developer.getByRole("tab", { name: "Logs" }).click()
      await expect(developer.getByRole("tabpanel", { name: "Logs" })).toBeVisible()
      await developer.getByRole("tab", { name: "Settings" }).click()
      await expect(developer.locator("main")).toContainText("kubectl exec")
      await developer.getByRole("link", { name: "Open YAML" }).click()
      await developer
        .locator("main")
        .getByRole("link", { name: new RegExp(`\\b${db.kind}\\b`) })
        .first()
        .click()
      const yaml = developer.getByRole("textbox", { name: `YAML of ${db.kind}/${db.name}` })
      await expect(yaml).toContainText(`kind: ${db.kind}`)
      await developer.goto(databasePage(db.path, db.name))
    })

    await test.step(`the Developer backs ${db.name} up to S3 and backs it up now`, async () => {
      await developer.getByRole("tab", { name: "Backups" }).click()
      const backups = developer.getByRole("region", { name: "Backups" })
      await backups.getByRole("button", { name: "Set up backups" }).click()
      const settings = developer.getByRole("dialog", { name: `Backup settings of ${db.name}` })
      await settings.getByRole("textbox", { name: "Endpoint" }).fill(s3)
      await settings.getByRole("textbox", { name: "Bucket" }).fill("backups")
      await settings.getByRole("textbox", { name: "Access key ID" }).fill(keys.access)
      await settings.getByRole("textbox", { name: "Secret access key" }).fill(keys.secret)
      await settings.getByRole("button", { name: "Set up backups", exact: true }).click()
      const plan = developer.getByRole("dialog", { name: `Back up ${db.name}` })
      await expect(plan).not.toContainText(keys.secret)
      await apply(developer, `Back up ${db.name}`)
      await expect(backups).toContainText(`s3://backups/${db.name}`, { timeout: 60_000 })

      // The operator restarts the members with backups first.
      const now = developer.getByRole("button", { name: "Back up now" })
      await expect(now).toBeEnabled({ timeout: 600_000 })
      await now.click()
      await apply(developer, `Back up ${db.name} now`)
      await expect(backups).toContainText("Restorable to", { timeout: 600_000 })
      await developer.getByRole("tab", { name: "Overview" }).click()
      await expect(developer.getByRole("main")).not.toContainText("No backup yet")
    })

    if (db.engine === "PostgreSQL") {
      await test.step(`the Developer restores ${db.name} into a new database`, async () => {
        await developer.goto(databasePage(db.path, db.name))
        await developer.getByRole("tab", { name: "Backups" }).click()
        // From the backup itself: the form offers other times only once the archived log covers
        // some, `archive_timeout` (5 minutes) after the first backup.
        await developer
          .getByRole("button", { name: /^Restore the backup of / })
          .first()
          .click()
        const drawer = developer.getByRole("dialog", { name: `Restore ${db.name}` })
        restored = await drawer.getByRole("textbox", { name: "New database name" }).inputValue()
        await drawer.getByRole("button", { name: "Start restore" }).click()
        await apply(developer, `Restore ${db.name} into ${restored}`)
        await developer.goto(databasePage(db.path, restored))
        await expect(developer.getByRole("region", { name: "Status" })).toContainText("Running", {
          timeout: 600_000,
        })
      })
    }
  }

  await test.step("the Viewer sees the databases but cannot back them up or read passwords", async () => {
    const viewer = await member(browser, viewerLink, "e2e-db-viewer", zeabur)
    for (const db of engines) {
      await viewer.goto(databasePage(db.path, db.name))
      await expect(viewer.getByRole("region", { name: "Status" })).toContainText("Running", {
        timeout: 60_000,
      })
      const connect = viewer.getByRole("tabpanel", { name: "Overview" })
      // Closed, naming the missing action, rather than refused after a click.
      await expect(connect.getByRole("button", { name: "Reveal" })).toBeDisabled()
      await expect(connect).toContainText(
        "You don't have permission to see secret values here. Ask a project admin.",
      )
      // Viewers do not read logs or open terminals; the tab has only the events.
      await expect(viewer.getByRole("tab", { name: "Logs" })).toHaveCount(0)
      await expect(viewer.getByRole("tab", { name: "Events" })).toBeVisible()
      await viewer.getByRole("tab", { name: "Connection" }).click()
      await expect(viewer.getByRole("tabpanel", { name: "Connection" })).toContainText(
        "Only the Developer role and above can see it.",
      )
      await viewer.locator("main header").first().getByRole("button", { name: "More" }).click()
      // A closed item has the reason in its name.
      await expect(
        viewer.getByRole("menuitem", { name: /^Terminal.*don't have permission/ }),
      ).toBeDisabled()
      await viewer.keyboard.press("Escape")
      await viewer.getByRole("tab", { name: "Backups" }).click()
      const backups = viewer.getByRole("region", { name: "Backups" })
      await expect(backups).toContainText("Restorable to")
      await expect(viewer.getByRole("button", { name: "Back up now" })).toBeDisabled()

      const refused = await planAndApply(viewer, project, [{ op: "create", object: db.backup }])
      expect(refused.status, JSON.stringify(refused.body)).toBe(403)
    }
    await viewer.context().close()
  })

  await test.step("the Developer disconnects and deletes the databases", async () => {
    for (const db of keep ? [] : engines) {
      await developer.goto(
        `/projects/${encodeURIComponent(project)}/services/Deployment/${service}?tab=variables`,
      )
      await developer.getByRole("button", { name: `Actions for ${db.variable}` }).click()
      await developer.getByRole("menuitem", { name: "Disconnect" }).click()
      const title = `Disconnect ${service} from ${db.name}`
      const plan = developer.getByRole("dialog", { name: title })
      // The database and its Secret stay; for MongoDB the password goes with the URL.
      await expect(plan).toContainText(`${db.name} and its secret`)
      for (const name of db.variables) await expect(plan).toContainText(name)
      await apply(developer, title)
      await expect
        .poll(
          async () => {
            const answer = await developer.request.get(
              `/api/v1/projects/${encodeURIComponent(project)}`,
            )
            const body = (await answer.json()) as ProjectDocument
            const own = body.services.find((s) => s.name === service)
            return (own?.containers.flatMap((c) => c.env.map((e) => e.name)) ?? []).filter((n) =>
              db.variables.includes(n),
            )
          },
          { timeout: 30_000 },
        )
        .toEqual([])
      await expect(developer.getByRole("main")).not.toContainText(`From database ${db.name}`)
      const deleted = await planAndApply(developer, project, [
        { op: "delete", resource: db.resource, name: db.name },
      ])
      expect(deleted.status, JSON.stringify(deleted.body)).toBe(200)
      if (db.engine === "PostgreSQL" && restored) {
        const gone = await planAndApply(developer, project, [
          { op: "delete", resource: db.resource, name: restored },
        ])
        expect(gone.status, JSON.stringify(gone.body)).toBe(200)
      }
      // The claims go with the database, and their volumes with them.
      const claims = db.path === "mongodb" ? `mongod-data-${db.name}-` : `${db.name}-`
      await expect.poll(() => claimsOf(developer, claims), { timeout: 300_000 }).toEqual([])
    }
    await developer.context().close()
  })
})
