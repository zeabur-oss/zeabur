import { execFile } from "node:child_process"
import { writeFile } from "node:fs/promises"
import { promisify } from "node:util"

import type { Page, TestInfo } from "@playwright/test"

import { claims, databases, projectDocument } from "../api.ts"
import { present } from "../present.ts"
import { expect, openMore, pageBar, test } from "../fixtures.ts"
import { deployForm, invite, member, planAndApply, signInAdmin, toast } from "./members.ts"

// Databases by role: a Developer creates a database, backs it up to S3 and restores the backup into
// a new database, which has the row written before the backup; a Viewer of the same project sees it
// but cannot back it up or read its password. The rows go through `kubectl exec` as the cluster's
// admin (KUBECONFIG).
// scripts/e2e-browser.sh sets, besides ZEABUR_E2E_URL and ZEABUR_E2E_NAMESPACE:
//
//   ZEABUR_E2E_DB_ADMIN_LINK   an invitation for `e2e-db-admin`, an admin account (`invite --admin`;
//                             links work once, so not the roles test's)
//   ZEABUR_E2E_S3_ENDPOINT     an S3 endpoint the cluster reaches, with the bucket `backups` and
//                             the keys below; set only when CloudNativePG runs in the cluster
//   ZEABUR_E2E_MONGODB         1 when the Percona Operator for MongoDB runs in the cluster too
//   ZEABUR_E2E_MYSQL           1 when MOCO does
//   ZEABUR_E2E_MARIADB         1 when mariadb-operator does
//   ZEABUR_E2E_PG_VERSION      the PostgreSQL version to pick in the form; the default when empty
//   ZEABUR_E2E_DB_KEEP         1 keeps the databases afterwards, to look at them
//   ZEABUR_E2E_SERVICE         the Deployment each database is connected to
const env = (name: string, fallback = "") => process.env[name] ?? fallback
const keep = env("ZEABUR_E2E_DB_KEEP") === "1"
const adminLink = env("ZEABUR_E2E_DB_ADMIN_LINK")
const project = env("ZEABUR_E2E_NAMESPACE")
const s3 = env("ZEABUR_E2E_S3_ENDPOINT")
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
const mysql = `mysql-${suffix}`
const mariadb = `mariadb-${suffix}`
// Names of the run's own, so a run that stopped halfway leaves nothing in the next one's way.
const prefix = `E2E_${suffix.toUpperCase()}`

/** The user services connect as, and the database they use. */
interface Login {
  user: string
  password: string
  database: string
}
interface Engine {
  engine: "PostgreSQL" | "MongoDB" | "MySQL" | "MariaDB"
  path: string
  name: string
  kind: string
  /** The connection's variable, of the Developer's own; the companions follow it. */
  variable: string
  variables: string[]
  resource: { group: string; version: string; resource: string }
  /** Where its backups go. */
  location: string
  /** What a Viewer may not create. */
  backup: object
  /** Its operator backs it up only on its schedule. */
  scheduleOnly?: boolean
  /** What its claims' names start with. */
  claims: (name: string) => string
  /** The command that runs `script` in the server's container of the database `name`. */
  shell: (name: string, script: string, login: Login) => string[]
  /** The script that writes the row `text`, and the one that prints it. */
  write: (text: string) => string
  update: (text: string) => string
  read: string
}
const sql = {
  // MOCO's `mysql` starts with `autocommit=0`.
  write: (text: string) =>
    `CREATE TABLE notes (body varchar(80)); BEGIN; INSERT INTO notes VALUES ('${text}'); COMMIT;`,
  update: (text: string) => `BEGIN; UPDATE notes SET body = '${text}'; COMMIT;`,
  read: "SELECT body FROM notes;",
}
const engines: Engine[] = [
  {
    engine: "PostgreSQL",
    path: "postgresql",
    name: postgres,
    kind: "Cluster",
    variable: `${prefix}_DATABASE_URL`,
    variables: [`${prefix}_DATABASE_URL`],
    resource: { group: "postgresql.cnpg.io", version: "v1", resource: "clusters" },
    location: `s3://backups/${postgres}`,
    backup: {
      apiVersion: "postgresql.cnpg.io/v1",
      kind: "Backup",
      metadata: { name: `${postgres}-viewer` },
      spec: { cluster: { name: postgres } },
    },
    claims: (name) => `${name}-`,
    shell: (name, script, { database }) => [
      `${name}-1`,
      "-c",
      "postgres",
      "--",
      "psql",
      "-d",
      database,
      "-tAc",
      script,
    ],
    ...sql,
  },
]
if (env("ZEABUR_E2E_MONGODB") === "1")
  engines.push({
    engine: "MongoDB",
    path: "mongodb",
    name: mongo,
    kind: "PerconaServerMongoDB",
    variable: `${prefix}_MONGO_URL`,
    variables: [`${prefix}_MONGOPASSWORD`, `${prefix}_MONGO_URL`],
    resource: { group: "psmdb.percona.com", version: "v1", resource: "perconaservermongodbs" },
    location: `s3://backups/${mongo}`,
    backup: {
      apiVersion: "psmdb.percona.com/v1",
      kind: "PerconaServerMongoDBBackup",
      metadata: { name: `${mongo}-viewer` },
      spec: { clusterName: mongo, storageName: "backups" },
    },
    claims: (name) => `mongod-data-${name}-`,
    shell: (name, script, { user, password }) => {
      const login = ["-u", user, "-p", password, "--authenticationDatabase", "admin"]
      return [
        `${name}-rs0-0`,
        "-c",
        "mongod",
        "--",
        "mongosh",
        "--quiet",
        ...login,
        "--eval",
        script,
      ]
    },
    write: (text) => `db.notes.insertOne({ body: "${text}" })`,
    update: (text) => `db.notes.updateOne({}, { $set: { body: "${text}" } })`,
    read: "print(db.notes.findOne()?.body)",
  })
if (env("ZEABUR_E2E_MYSQL") === "1")
  engines.push({
    engine: "MySQL",
    path: "mysql",
    name: mysql,
    kind: "MySQLCluster",
    variable: `${prefix}_MYSQL_DATABASE_URL`,
    variables: [`${prefix}_MYSQL_MYSQLPASSWORD`, `${prefix}_MYSQL_DATABASE_URL`],
    resource: { group: "moco.cybozu.com", version: "v1beta2", resource: "mysqlclusters" },
    location: `s3://backups/moco/${project}/${mysql}`,
    scheduleOnly: true,
    backup: {
      apiVersion: "moco.cybozu.com/v1beta2",
      kind: "BackupPolicy",
      metadata: { name: `${mysql}-viewer` },
      spec: {},
    },
    claims: (name) => `mysql-data-moco-${name}-`,
    shell: (name, script, { user, password, database }) => {
      const client = ["mysql", "-h", "127.0.0.1", "--get-server-public-key", "-u", user]
      const run = ["env", `MYSQL_PWD=${password}`, ...client, database, "-Ne", script]
      return [`moco-${name}-0`, "-c", "mysqld", "--", ...run]
    },
    ...sql,
  })
if (env("ZEABUR_E2E_MARIADB") === "1")
  engines.push({
    engine: "MariaDB",
    path: "mariadb",
    name: mariadb,
    kind: "MariaDB",
    variable: `${prefix}_MARIADB_DATABASE_URL`,
    variables: [`${prefix}_MARIADB_MYSQLPASSWORD`, `${prefix}_MARIADB_DATABASE_URL`],
    resource: { group: "k8s.mariadb.com", version: "v1alpha1", resource: "mariadbs" },
    claims: (name) => `storage-${name}-`,
    location: `s3://backups/${mariadb}`,
    backup: {
      apiVersion: "k8s.mariadb.com/v1alpha1",
      kind: "Backup",
      metadata: { name: `${mariadb}-viewer` },
      spec: { mariaDbRef: { name: mariadb } },
    },
    shell: (name, script, { user, password, database }) => {
      const run = ["env", `MYSQL_PWD=${password}`, "mariadb", "-u", user, database, "-Ne", script]
      return [`${name}-0`, "-c", "mariadb", "--", ...run]
    },
    ...sql,
  })
const databasePage = (path: string, name: string) =>
  `/projects/${encodeURIComponent(project)}/databases/${path}/${name}`

/** The time in `minutes`, as a time field of `page` takes it. */
const clockIn = (page: Page, minutes: number) =>
  page.evaluate((later) => {
    const at = new Date(Date.now() + later * 60_000)
    return [at.getHours(), at.getMinutes()].map((n) => String(n).padStart(2, "0")).join(":")
  }, minutes)

const kubectl = async (args: string[]) =>
  (
    await promisify(execFile)("kubectl", ["-n", project, ...args], { timeout: 60_000 })
  ).stdout.trim()

/** Runs `script` in the server of the database `name` of `db`'s engine, as the user its services
 * connect as; what it prints. */
async function run(page: Page, db: Engine, name: string, script: string): Promise<string> {
  const items = await databases(page, project)
  const connection = items.find((d) => d.kind === db.kind && d.name === name)?.connection
  if (!connection) throw new Error(`no connection of ${name}`)
  const { secretName, usernameKey, passwordKey, username, database } = connection
  const secret = JSON.parse(await kubectl(["get", "secret", secretName, "-o", "json"])) as {
    data: Record<string, string>
  }
  const value = (key: string) => Buffer.from(secret.data[key] ?? "", "base64").toString()
  const login = {
    user: username ?? value(usernameKey ?? ""),
    password: value(passwordKey),
    database: database ?? "",
  }
  return kubectl(["exec", ...db.shell(name, script, login)])
}

/** Waits for the restore into the MongoDB database `copy` and, when it failed, starts it again as
 * the page offers. The Percona operator may start the first one before the new database's backup
 * agent listens, and gives up: https://github.com/zeabur-oss/zeabur/issues/2293 */
async function restoreAgainIfFailed(page: Page, copy: string) {
  type Attempt = {
    metadata: { uid: string }
    spec: { clusterName: string }
    status?: { state?: string }
  }
  const seen = new Set<string>()
  for (let tries = 0; tries <= 3; tries++) {
    let state: string | undefined
    await expect
      .poll(
        async () => {
          const raw = await kubectl([
            "get",
            "perconaservermongodbrestores.psmdb.percona.com",
            "-o",
            "json",
          ])
          const { items } = JSON.parse(raw) as { items: Attempt[] }
          const next = items.find((r) => r.spec.clusterName === copy && !seen.has(r.metadata.uid))
          state = next?.status?.state
          if (!next || !state || !["ready", "error", "rejected"].includes(state)) return false
          seen.add(next.metadata.uid)
          return true
        },
        { timeout: 300_000 },
      )
      .toBe(true)
    if (state === "ready") return
    if (tries === 3) throw new Error("MongoDB restore ended with " + state)
    await page.reload()
    const note = page.getByRole("note").filter({ hasText: "couldn't be restored" })
    await note.getByRole("button", { name: "Try again" }).click()
    await apply(page, `Restore the backup into ${copy} again`)
  }
}

/** Restores the MariaDB `copy` once more, with the Job that loads its users started before the
 * restore: the restore cannot start until the Secret of its S3 keys exists. The row the app user
 * then reads. */
async function restoreAfterItsUsersJob(page: Page, db: Engine, copy: string, info: TestInfo) {
  interface S3 {
    accessKeyIdSecretKeyRef: { name: string }
    secretAccessKeySecretKeyRef: { name: string }
  }
  const read = async <T>(kind: string, name: string) =>
    (JSON.parse(await kubectl(["get", kind, name, "-o", "json"])) as { spec: T }).spec
  const create = async (kind: string, name: string, rest: object, apiVersion: string) => {
    const file = info.outputPath(`${name}-${kind}.json`)
    await writeFile(file, JSON.stringify({ apiVersion, kind, metadata: { name }, ...rest }))
    await kubectl(["create", "-f", file])
  }
  const operator = "k8s.mariadb.com/v1alpha1"
  const name = `late-${db.name}`
  const users = `${name}-load-users`

  const spec = await read<{ bootstrapFrom: { s3: S3 } }>("mariadbs.k8s.mariadb.com", copy)
  const { s3: bucket } = spec.bootstrapFrom
  bucket.accessKeyIdSecretKeyRef = { ...bucket.accessKeyIdSecretKeyRef, name }
  bucket.secretAccessKeySecretKeyRef = { ...bucket.secretAccessKeySecretKeyRef, name }
  const job = await read<{ mariaDbRef: object; sqlConfigMapKeyRef?: object }>(
    "sqljobs.k8s.mariadb.com",
    `${copy}-load-users`,
  )
  delete job.sqlConfigMapKeyRef
  job.mariaDbRef = { name, waitForIt: false }
  await create("MariaDB", name, { spec }, operator)
  await create("SqlJob", users, { spec: job }, operator)
  try {
    const pods = (of: string, path: string) =>
      kubectl(["get", "pods", "-l", `batch.kubernetes.io/job-name=${of}`, "-o", `jsonpath=${path}`])
    await expect
      .poll(() => pods(`${name}-restore`, "{.items[*].status.initContainerStatuses[*].state}"), {
        timeout: 300_000,
      })
      .toContain("CreateContainerConfigError")
    await expect
      .poll(() => pods(users, "{.items[*].status.containerStatuses[*].state}"), {
        timeout: 300_000,
      })
      .toMatch(/running|Completed/)
    const stringData = { AWS_ACCESS_KEY_ID: keys.access, AWS_SECRET_ACCESS_KEY: keys.secret }
    await create("Secret", name, { stringData }, "v1")
    await expect
      .poll(() => kubectl(["get", "job", users, "-o", "jsonpath={.status.succeeded}"]), {
        timeout: 300_000,
      })
      .toBe("1")
    return await run(page, db, name, db.read)
  } finally {
    await kubectl(["delete", "sqljobs.k8s.mariadb.com", users, "--wait=false"])
    await kubectl(["delete", "mariadbs.k8s.mariadb.com", name, "--wait=false"])
    await kubectl(["delete", "secret", name, "--ignore-not-found", "--wait=false"])
    await kubectl(["delete", "pvc", `storage-${name}-0`, "--ignore-not-found", "--wait=false"])
  }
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
}, testInfo) => {
  test.setTimeout(engines.length * 900_000)
  let developerLink = ""
  let viewerLink = ""

  await test.step("the admin invites a Developer and a Viewer of the project", async () => {
    await signInAdmin(page, adminLink)
    developerLink = await invite(page, "e2e-db-developer", [{ project, role: "developer" }])
    viewerLink = await invite(page, "e2e-db-viewer", [{ project, role: "viewer" }])
  })

  const developer = await member(browser, developerLink, "e2e-db-developer", zeabur)
  const restored = new Map<Engine, string>()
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
      await form.getByRole("textbox", { name: "Disk size" }).fill("1Gi")
      await expect(form.getByRole("region", { name: "Will be created" })).toContainText(
        "nothing takes over",
      )
      await deployForm(developer, "Create")

      await developer.goto(databasePage(db.path, db.name))
      await expect(developer.getByRole("heading", { level: 1, name: db.name })).toBeVisible()
      // The first run pulls the database image.
      await expect(pageBar(developer).getByRole("status")).toContainText("Running", {
        timeout: 600_000,
      })
    })

    await test.step(`the Developer connects ${db.name} to ${service}`, async () => {
      await developer.getByRole("tab", { name: "Connection" }).click()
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
            const body = await projectDocument(developer, project)
            const own = present(
              body.services.find((s) => s.name === service),
              service,
            )
            const variables = own.containers.flatMap((c) => c.env.map((e) => e.name))
            expect(variables).toEqual(expect.arrayContaining(db.variables))
            const pods = own.pods
            // Old replicas leave once the new ones are ready; a new one stuck on the Secret stays.
            return pods.length > 0 && pods.every((pod) => pod.ready)
          },
          { timeout: 180_000 },
        )
        .toBe(true)
      await developer.goto(databasePage(db.path, db.name))
    })

    await test.step(`the Developer reads ${db.name} as YAML and has a terminal`, async () => {
      await developer.getByRole("tab", { name: "Logs" }).click()
      const logs = developer.getByRole("tabpanel", { name: "Logs" })
      await logs.getByRole("button", { name: "Log options" }).click()
      await expect(developer.getByRole("menuitem", { name: "Open terminal" })).toBeEnabled()
      await developer.keyboard.press("Escape")
      await developer.getByRole("tab", { name: "Settings" }).click()
      await expect(developer.locator("main")).toContainText("kubectl exec")
      await developer.getByRole("link", { name: "Open YAML" }).click()
      const yaml = developer.getByRole("textbox", { name: `YAML of ${db.kind}/${db.name}` })
      await expect(yaml).toContainText(`kind: ${db.kind}`)
      await developer.goto(databasePage(db.path, db.name))
    })

    const row = `written before the backup of ${db.name}`
    await test.step(`a row is written to ${db.name}`, async () => {
      await run(developer, db, db.name, db.write(row))
      expect(await run(developer, db, db.name, db.read)).toBe(row)
    })

    await test.step(`the Developer backs ${db.name} up to S3`, async () => {
      await developer.getByRole("tab", { name: "Backups" }).click()
      const backups = developer.getByRole("region", { name: "Backups" })
      await backups.getByRole("button", { name: "Set up backups" }).click()
      const settings = developer.getByRole("dialog", { name: `Backup settings of ${db.name}` })
      await settings.getByRole("textbox", { name: "Endpoint" }).fill(s3)
      await settings.getByRole("textbox", { name: "Bucket" }).fill("backups")
      await settings.getByRole("textbox", { name: "Access key ID" }).fill(keys.access)
      await settings.getByRole("textbox", { name: "Secret access key" }).fill(keys.secret)
      // Time enough to apply the changes before the first scheduled backup.
      if (db.scheduleOnly)
        await settings.getByLabel("Time", { exact: true }).fill(await clockIn(developer, 5))
      await settings.getByRole("button", { name: "Set up backups", exact: true }).click()
      const plan = developer.getByRole("dialog", { name: `Back up ${db.name}` })
      await expect(plan).not.toContainText(keys.secret)
      await apply(developer, `Back up ${db.name}`)
      await expect(backups).toContainText(db.location, { timeout: 60_000 })

      if (!db.scheduleOnly) {
        // The operator restarts the members with backups first.
        const now = backups.getByRole("button", { name: "Back up now" })
        await expect(now).toBeEnabled({ timeout: 600_000 })
        await now.click()
        await apply(developer, `Back up ${db.name} now`)
      }
      await expect(backups).toContainText("Restorable to", { timeout: 600_000 })
      await developer.getByRole("tab", { name: "Overview" }).click()
      await expect(developer.getByRole("main")).not.toContainText("No backup yet")
    })

    await test.step(`the Developer restores ${db.name} into a new database with the row`, async () => {
      await developer.goto(databasePage(db.path, db.name))
      await developer.getByRole("tab", { name: "Backups" }).click()
      // From the backup itself: PostgreSQL offers other times only once the archived log covers
      // some, `archive_timeout` (5 minutes) after the first backup.
      await developer
        .getByRole("button", { name: /^Restore the backup of / })
        .first()
        .click()
      const drawer = developer.getByRole("dialog", { name: `Restore ${db.name}` })
      const copy = await drawer.getByRole("textbox", { name: "New database name" }).inputValue()
      expect(copy).not.toBe(db.name)
      const later = `written after the backup of ${db.name}`
      await run(developer, db, db.name, db.update(later))
      expect(await run(developer, db, db.name, db.read)).toBe(later)
      restored.set(db, copy)
      await drawer.getByRole("button", { name: "Start restore" }).click()
      await apply(developer, `Restore ${db.name} to a new database named ${copy}`)
      await developer.goto(databasePage(db.path, copy))
      await expect(pageBar(developer).getByRole("status")).toContainText("Running", {
        timeout: 600_000,
      })
      if (db.engine === "MongoDB") {
        const image = (name: string) =>
          kubectl([
            "get",
            "perconaservermongodbs.psmdb.percona.com",
            name,
            "-o",
            "jsonpath={.spec.backup.image}",
          ])
        const original = await image(db.name)
        expect(original).toBeTruthy()
        expect(await image(copy)).toBe(original)
        await restoreAgainIfFailed(developer, copy)
      }
      await expect(async () => {
        expect(await run(developer, db, copy, db.read)).toBe(row)
      }).toPass({ timeout: 300_000 })
      expect(await run(developer, db, db.name, db.read)).toBe(later)
    })

    if (db.engine === "MariaDB")
      await test.step(`${db.name} restores its users also when their Job starts first`, async () => {
        const copy = present(restored.get(db))
        expect(await restoreAfterItsUsersJob(developer, db, copy, testInfo)).toBe(row)
      })
  }

  await test.step("the Viewer sees the databases but cannot back them up or read passwords", async () => {
    const viewer = await member(browser, viewerLink, "e2e-db-viewer", zeabur)
    for (const db of engines) {
      await viewer.goto(databasePage(db.path, db.name))
      await expect(pageBar(viewer).getByRole("status")).toContainText("Running", {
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
      await openMore(viewer)
      await expect(viewer.getByRole("menuitem", { name: "YAML" })).toBeVisible()
      await expect(viewer.getByRole("menuitem", { name: /Terminal|Delete|Rename/ })).toHaveCount(0)
      await viewer.keyboard.press("Escape")
      await viewer.getByRole("tab", { name: "Backups" }).click()
      const backups = viewer.getByRole("region", { name: "Backups" })
      await expect(backups).toContainText("Restorable to")
      const now = backups.getByRole("button", { name: "Back up now" })
      if (db.scheduleOnly) await expect(now).toHaveCount(0)
      else await expect(now).toBeDisabled()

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
      // The row moves into its group once the databases are read, and an open menu would close.
      await expect(developer.getByRole("main")).toContainText(`From database ${db.name}`)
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
            const body = await projectDocument(developer, project)
            const own = present(
              body.services.find((s) => s.name === service),
              service,
            )
            return own.containers
              .flatMap((c) => c.env.map((e) => e.name))
              .filter((n) => db.variables.includes(n))
          },
          { timeout: 30_000 },
        )
        .toEqual([])
      await expect(developer.getByRole("main")).not.toContainText(`From database ${db.name}`)
      const copy = present(restored.get(db))
      const names = [db.name, copy]
      const remaining = async () => {
        const items = await databases(developer, project)
        return names.filter((name) =>
          items.some((item) => item.kind === db.kind && item.name === name),
        )
      }
      expect(await remaining()).toEqual(names)
      const before = await claims(developer, project)
      const volumes = (name: string, of = db) =>
        before.filter((claim) => claim.startsWith(of.claims(name)))
      const copied = volumes(copy)
      const original = volumes(db.name).filter((claim) => !copied.includes(claim))
      expect(original).not.toEqual([])
      expect(copied).not.toEqual([])
      for (const name of names) {
        const deleted = await planAndApply(developer, project, [
          { op: "delete", resource: db.resource, name },
        ])
        expect(deleted.status, JSON.stringify(deleted.body)).toBe(200)
        await expect.poll(remaining, { timeout: 300_000 }).toEqual(name === copy ? [] : [copy])
      }
      // The work volumes of an engine's backup Jobs go with it too, so only data volumes count.
      const others = engines
        .filter((other) => other !== db)
        .flatMap((other) => [
          ...volumes(other.name, other),
          ...volumes(present(restored.get(other)), other),
        ])
      const data = new Set([...original, ...copied, ...others])
      await expect
        .poll(async () => (await claims(developer, project)).filter((claim) => data.has(claim)), {
          timeout: 300_000,
        })
        .toEqual(before.filter((claim) => others.includes(claim)))
    }
    await developer.context().close()
  })
})
