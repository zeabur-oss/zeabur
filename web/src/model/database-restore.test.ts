import { describe, expect, test } from "bun:test"

import type { Target } from "@/model/connect"
import {
  keptSecret,
  inputTime,
  timeOfInput,
  pointInTime,
  pointServices,
  recoveryRange,
  restoreChanges,
  restoredName,
  restoreKin,
  restorePoints,
} from "@/model/database-restore"
import type { Database } from "@/model/databases"
import type { Service } from "@/model/service"
import { at } from "@/test/fixtures"

type Body = {
  kind: string
  metadata: { name: string; labels?: object; annotations?: object }
  spec?: unknown
  stringData?: Record<string, string>
}

const isBody = (object: unknown): object is Body =>
  typeof object === "object" && object !== null && "kind" in object && "metadata" in object
const bodies = (changes: ReturnType<typeof restoreChanges>) =>
  changes.map((c) => (c.op === "create" && isBody(c.object) ? c.object : undefined))

const run = (name: string, restoreFrom?: string, outcome = "succeeded") => ({
  name,
  provider: "x",
  outcome,
  restoreFrom,
  startedAt: "2026-10-22T03:01:00Z",
  targets: [],
})

const base = (patch: Partial<Database>): Database =>
  ({
    name: "shop",
    members: 1,
    storage: "5Gi",
    storageClass: "fast",
    pods: [],
    claims: [],
    state: "ready",
    connection: {
      host: "shop-rw.demo.svc",
      port: 5432,
      secretName: "shop-app",
      passwordKey: "password",
    },
    app: { username: "app", database: "app", secretName: "shop-app", passwordKey: "password" },
    backups: { schedules: [], runs: [], ready: true, standing: { state: "ok" } },
    ...patch,
  }) as Database

const point = { backup: "shop-1", time: "2026-10-22T03:01:00Z", from: "20261022T030000" }

describe("restore points", () => {
  test("are the succeeded runs that name what to restore", () => {
    const pg = base({
      engine: "postgresql",
      backups: {
        schedules: [],
        ready: true,
        runs: [run("a", "id-a"), run("b", undefined), run("c", "id-c", "failed")],
        standing: { state: "ok", restorableTo: "2026-10-22T03:01:00Z" },
      } as Database["backups"],
    })
    expect(restorePoints(pg).map((p) => p.from)).toEqual(["id-a"])
  })

  test("there are none once the server says nothing can be restored", () => {
    const gone = base({
      backups: {
        schedules: [],
        ready: false,
        runs: [run("a", "id-a")],
        standing: { state: "off" },
      } as Database["backups"],
    })
    expect(restorePoints(gone)).toEqual([])
  })

  test("the new name is the original's with the date, cut to fit", () => {
    const now = new Date(2026, 9, 3)
    expect(restoredName("shop", now)).toBe("shop-restored-1003")
    expect(restoredName("a-very-long-database-name", now)).toBe("a-very-long-data-restored-1003")
  })
})

describe("restoring into a new database", () => {
  test("PostgreSQL recovers from the backup's ID through the plugin, without the original's backups", () => {
    const pg = base({
      engine: "postgresql",
      apiVersion: "postgresql.cnpg.io/v1",
      kind: "Cluster",
      backups: {
        schedules: [],
        runs: [],
        ready: true,
        standing: { state: "ok" },
        store: { name: "shop-backups", inUse: true },
      },
      object: {
        spec: { instances: 2, plugins: [{ name: "barman-cloud.cloudnative-pg.io" }] },
      },
    })
    const [cluster] = bodies(restoreChanges(pg, point, "copy", "demo"))
    expect(cluster?.metadata).toEqual({
      name: "copy",
      labels: { "zeabur.com/database": "copy" },
      annotations: {
        "zeabur.com/restored-from": "shop",
        "zeabur.com/restored-backup": "shop-1",
        "zeabur.com/restored-time": "2026-10-22T03:01:00Z",
      },
    })
    expect(at(cluster, "spec", "instances")).toBe(2)
    expect(at(cluster, "spec", "plugins")).toBeUndefined()
    expect(at(cluster, "spec", "bootstrap", "recovery")).toEqual({
      source: "shop",
      database: "app",
      owner: "app",
      recoveryTarget: { backupID: "20261022T030000", targetImmediate: true },
    })
    expect(at(cluster, "spec", "externalClusters", 0, "plugin", "parameters")).toEqual({
      barmanObjectName: "shop-backups",
      serverName: "shop",
    })
  })

  test("PostgreSQL reads the backups under the server name the original archives with", () => {
    const pg = base({
      engine: "postgresql",
      apiVersion: "postgresql.cnpg.io/v1",
      kind: "Cluster",
      backups: {
        schedules: [],
        runs: [],
        ready: true,
        standing: { state: "ok" },
        store: { name: "shop-backups", inUse: true },
      },
      object: {
        spec: {
          plugins: [
            {
              name: "barman-cloud.cloudnative-pg.io",
              isWALArchiver: true,
              parameters: { barmanObjectName: "shop-backups", serverName: "shop-2025" },
            },
          ],
        },
      },
    })
    const [cluster] = bodies(restoreChanges(pg, point, "copy", "demo"))
    expect(at(cluster, "spec", "externalClusters", 0, "plugin", "parameters")).toEqual({
      barmanObjectName: "shop-backups",
      serverName: "shop-2025",
    })
  })

  test("PostgreSQL with backups turned off reads the backups under the kept server name", () => {
    const pg = base({
      engine: "postgresql",
      apiVersion: "postgresql.cnpg.io/v1",
      kind: "Cluster",
      backups: {
        schedules: [],
        runs: [],
        ready: true,
        standing: { state: "ok" },
        store: { name: "shop-backups", inUse: false },
      },
      object: {
        spec: {
          plugins: [
            {
              name: "barman-cloud.cloudnative-pg.io",
              enabled: false,
              isWALArchiver: true,
              parameters: { barmanObjectName: "shop-backups", serverName: "shop-2025" },
            },
          ],
        },
      },
    })
    const [cluster] = bodies(restoreChanges(pg, point, "copy", "demo"))
    expect(at(cluster, "spec", "plugins")).toBeUndefined()
    expect(at(cluster, "spec", "externalClusters", 0, "plugin", "parameters")).toEqual({
      barmanObjectName: "shop-backups",
      serverName: "shop-2025",
    })
  })

  test("PostgreSQL recovers to a point in time inside the window, given in UTC", () => {
    const pg = base({
      engine: "postgresql",
      apiVersion: "postgresql.cnpg.io/v1",
      kind: "Cluster",
      backups: {
        schedules: [],
        runs: [],
        ready: true,
        standing: {
          state: "ok",
          anyTimeFrom: "2026-10-20T03:00:00Z",
          restorableTo: "2026-10-25T11:55:00Z",
        },
        store: { name: "shop-backups", inUse: true },
      },
      object: { spec: { instances: 1 } },
    })
    expect(recoveryRange(pg)).toEqual({
      from: new Date("2026-10-20T03:00:00Z"),
      to: new Date("2026-10-25T11:55:00Z"),
    })
    // What the person types is in the zone the page shows; the plan says the instant in UTC.
    const typed = new Date("2026-10-24T07:30:05Z")
    expect(inputTime(typed, true)).toBe("2026-10-24T07:30:05")
    for (const utc of [true, false]) expect(timeOfInput(inputTime(typed, utc), utc)).toEqual(typed)
    expect(timeOfInput("", true)).toBeUndefined()
    const point = pointInTime(new Date("2026-10-24T07:30:05.123Z"))
    expect(point.target).toBe("2026-10-24T07:30:05Z")
    const [cluster] = bodies(restoreChanges(pg, point, "copy", "demo"))
    expect(at(cluster, "spec", "bootstrap", "recovery", "recoveryTarget")).toEqual({
      targetTime: "2026-10-24T07:30:05Z",
    })
    expect(cluster?.metadata.annotations).toMatchObject({
      "zeabur.com/restored-time": "2026-10-24T07:30:05Z",
    })
  })

  test("MongoDB keeps the original's users Secret and restores the destination into the copy", () => {
    const s3 = { bucket: "b", prefix: "shop", credentialsSecret: "shop-backups-s3" }
    const mongo = base({
      engine: "mongodb",
      apiVersion: "psmdb.percona.com/v1",
      kind: "PerconaServerMongoDB",
      backups: {
        schedules: [],
        runs: [],
        ready: true,
        standing: { state: "ok" },
        store: { name: "backups", inUse: true },
      },
      object: {
        metadata: { finalizers: ["percona.com/delete-psmdb-pvc"] },
        spec: {
          secrets: { users: "shop-secrets" },
          backup: { enabled: true, storages: { backups: { s3 } }, tasks: [{ name: "x" }] },
        },
      },
    })
    const [cluster, restore] = bodies(
      restoreChanges(mongo, { ...point, from: "s3://b/shop/2026" }, "copy", "demo"),
    )
    expect(at(cluster, "spec", "backup", "tasks")).toEqual([])
    expect(at(cluster, "spec", "secrets", "users")).toBe("shop-secrets")
    expect(restore).toMatchObject({
      kind: "PerconaServerMongoDBRestore",
      spec: {
        clusterName: "copy",
        backupSource: { type: "logical", destination: "s3://b/shop/2026", s3 },
      },
    })
  })

  test("a MongoDB copy runs the backup agent when the original has backups off", () => {
    const mongo = base({
      engine: "mongodb",
      apiVersion: "psmdb.percona.com/v1",
      kind: "PerconaServerMongoDB",
      backups: {
        schedules: [],
        runs: [],
        ready: true,
        standing: { state: "ok" },
        store: { name: "backups", inUse: true },
      },
      object: {
        metadata: {},
        spec: { backup: { enabled: false, storages: { backups: { s3: {} } }, tasks: [] } },
      },
    })
    const [cluster] = bodies(restoreChanges(mongo, point, "copy", "demo"))
    expect(at(cluster, "spec", "backup", "enabled")).toBe(true)
    expect(at(cluster, "spec", "backup", "tasks")).toEqual([])
  })

  test("a copy of a MongoDB 8 keeps rseq in glibc", () => {
    const mongo = base({
      engine: "mongodb",
      apiVersion: "psmdb.percona.com/v1",
      kind: "PerconaServerMongoDB",
      backups: {
        schedules: [],
        runs: [],
        ready: true,
        standing: { state: "ok" },
        store: { name: "backups", inUse: true },
      },
      object: {
        metadata: {},
        spec: {
          image: "percona/percona-server-mongodb:8.0.32-14",
          replsets: [{ name: "rs0", size: 1 }],
          backup: { enabled: true, storages: { backups: { s3: {} } } },
        },
      },
    })
    const [cluster] = bodies(restoreChanges(mongo, point, "copy", "demo"))
    expect(at(cluster, "spec", "replsets", 0, "env")).toEqual([
      { name: "GLIBC_TUNABLES", value: "glibc.pthread.rseq=1" },
    ])
  })

  test("a copy of a MongoDB from the catalog runs with an account of its own", () => {
    const copyOf = (account: string) =>
      bodies(
        restoreChanges(
          base({
            name: "shop",
            engine: "mongodb",
            apiVersion: "psmdb.percona.com/v1",
            kind: "PerconaServerMongoDB",
            object: {
              metadata: {},
              spec: { replsets: [{ name: "rs0", size: 1, serviceAccountName: account }] },
            },
          }),
          point,
          "copy",
          "demo",
        ),
      )
    const own = copyOf("shop-workload")
    expect(own.map((o) => o?.kind)).toEqual([
      "ServiceAccount",
      "PerconaServerMongoDB",
      "PerconaServerMongoDBRestore",
    ])
    expect(own[0]).toMatchObject({
      metadata: { name: "copy-workload" },
      automountServiceAccountToken: false,
    })
    expect(at(own[1], "spec", "replsets", 0, "serviceAccountName")).toBe("copy-workload")
    expect(at(copyOf("custom")[0], "spec", "replsets", 0, "serviceAccountName")).toBe("custom")
  })

  test("MySQL restores to the backup's time, reading the same bucket and the same app Secret", () => {
    const mysql = base({
      engine: "mysql",
      apiVersion: "moco.cybozu.com/v1beta2",
      kind: "MySQLCluster",
      backups: {
        schedules: [],
        runs: [],
        ready: true,
        standing: { state: "ok" },
        store: {
          name: "shop-backups",
          destination: "s3://b/moco/demo/shop",
          endpoint: "https://s3.test",
          secretName: "shop-backups-s3",
          inUse: true,
        },
      },
      object: {
        metadata: {
          annotations: { "zeabur.com/app-database": "app", "zeabur.com/app-secret": "shop-app" },
        },
        spec: { replicas: 3, backupPolicyName: "shop-backups" },
      },
    })
    const made = bodies(
      restoreChanges(mysql, { ...point, from: "2026-10-22T03:00:00Z" }, "copy", "demo"),
    )
    const cluster = made.find((b) => b?.kind === "MySQLCluster")
    const account = made.find((b) => b?.kind === "ServiceAccount")
    expect(account).not.toHaveProperty("automountServiceAccountToken")
    expect(at(cluster, "spec", "restore")).toMatchObject({
      jobConfig: { serviceAccountName: account?.metadata.name },
    })
    expect(cluster?.metadata.annotations).toMatchObject({ "zeabur.com/app-secret": "shop-app" })
    expect(at(cluster, "spec", "backupPolicyName")).toBeUndefined()
    expect(at(cluster, "spec", "restore")).toMatchObject({
      sourceName: "shop",
      sourceNamespace: "demo",
      restorePoint: "2026-10-22T03:00:00Z",
      jobConfig: {
        bucketConfig: { bucketName: "b", endpointURL: "https://s3.test" },
        envFrom: [{ secretRef: { name: "shop-backups-s3" } }],
        threads: 2,
        cpu: "500m",
        memory: "1Gi",
      },
    })
  })

  test("MariaDB starts from the scheduled Backup, with an app password of its own", () => {
    const maria = base({
      engine: "mariadb",
      apiVersion: "k8s.mariadb.com/v1alpha1",
      kind: "MariaDB",
      backups: {
        schedules: [],
        runs: [],
        ready: true,
        standing: { state: "ok" },
        store: { name: "shop-scheduled", inUse: true },
      },
      object: {
        spec: {
          rootPasswordSecretKeyRef: { name: "shop-root", key: "password" },
          passwordSecretKeyRef: { name: "shop-app", key: "password" },
        },
      },
    })
    const [secret, server] = bodies(
      restoreChanges(maria, { ...point, from: "2026-10-22T03:01:00Z" }, "copy", "demo"),
    )
    expect(secret?.metadata.name).toBe("copy-app")
    expect(at(server, "spec", "rootPasswordSecretKeyRef", "name")).toBe("shop-root")
    expect(at(server, "spec", "passwordSecretKeyRef", "name")).toBe("copy-app")
    expect(at(server, "spec", "bootstrapFrom")).toEqual({
      backupRef: { name: "shop-scheduled" },
      targetRecoveryTime: "2026-10-22T03:01:00Z",
    })
  })
})

describe("the copy's own Secrets", () => {
  const values = { password: "from-backup" }

  test("MongoDB's copy gets a users Secret of its own with the original's values", () => {
    const mongo = base({
      engine: "mongodb",
      apiVersion: "psmdb.percona.com/v1",
      kind: "PerconaServerMongoDB",
      backups: {
        schedules: [],
        runs: [],
        ready: true,
        standing: { state: "ok" },
        store: { name: "backups", inUse: true },
      },
      object: {
        spec: { secrets: { users: "shop-users" }, backup: { storages: { backups: { s3: {} } } } },
      },
    })
    expect(keptSecret(mongo)).toEqual({ name: "shop-users", suffix: "secrets" })
    const changes = bodies(restoreChanges(mongo, point, "copy", "demo", values))
    const secret = changes.find((b) => b?.kind === "Secret")
    const cluster = changes.find((b) => b?.kind === "PerconaServerMongoDB")
    expect(secret?.metadata.name).toBe("copy-secrets")
    expect(secret?.stringData).toEqual(values)
    expect(at(cluster, "spec", "secrets", "users")).toBe("copy-secrets")
  })

  test("MySQL's copy names an app Secret of its own with the original's password", () => {
    const mysql = base({
      engine: "mysql",
      apiVersion: "moco.cybozu.com/v1beta2",
      kind: "MySQLCluster",
      backups: {
        schedules: [],
        runs: [],
        ready: true,
        standing: { state: "ok" },
        store: { name: "p", inUse: true },
      },
      object: {
        metadata: { annotations: { "zeabur.com/app-secret": "shop-app" } },
        spec: {},
      },
    })
    expect(keptSecret(mysql)).toEqual({ name: "shop-app", suffix: "app" })
    const changes = bodies(restoreChanges(mysql, point, "copy", "demo", values))
    const secret = changes.find((b) => b?.kind === "Secret")
    const cluster = changes.find((b) => b?.kind === "MySQLCluster")
    expect(secret?.metadata.name).toBe("copy-app")
    expect(secret?.stringData).toEqual(values)
    expect(cluster?.metadata.annotations).toMatchObject({ "zeabur.com/app-secret": "copy-app" })
  })

  test("restoring a catalog MariaDB makes a restricted workload account for the copy", () => {
    const maria = base({
      engine: "mariadb",
      apiVersion: "k8s.mariadb.com/v1alpha1",
      kind: "MariaDB",
      backups: {
        schedules: [],
        runs: [],
        ready: true,
        standing: { state: "ok" },
        store: { name: "s", inUse: true },
      },
      object: {
        spec: {
          serviceAccountName: "shop-workload",
          rootPasswordSecretKeyRef: { name: "shop-root", key: "password", generate: true },
          passwordSecretKeyRef: { name: "shop-app", key: "password", generate: true },
        },
      },
    })
    const changes = bodies(restoreChanges(maria, point, "copy", "demo", values))
    expect(changes.find((b) => b?.kind === "ServiceAccount")).toMatchObject({
      metadata: { name: "copy-workload", labels: { "zeabur.com/database": "copy" } },
      automountServiceAccountToken: false,
    })
    const server = changes.find((b) => b?.kind === "MariaDB")
    expect(server?.spec).toMatchObject({
      serviceAccountName: "copy-workload",
      rootPasswordSecretKeyRef: { name: "copy-root", generate: false },
      passwordSecretKeyRef: { name: "copy-app", generate: false },
    })
    expect(at(maria.object, "spec", "serviceAccountName")).toBe("shop-workload")
  })

  test("MariaDB's copy gets a root Secret of its own with the original's password", () => {
    const maria = base({
      engine: "mariadb",
      apiVersion: "k8s.mariadb.com/v1alpha1",
      kind: "MariaDB",
      backups: {
        schedules: [],
        runs: [],
        ready: true,
        standing: { state: "ok" },
        store: { name: "s", inUse: true },
      },
      object: {
        spec: { rootPasswordSecretKeyRef: { name: "shop-root", key: "password" } },
      },
    })
    expect(keptSecret(maria)).toEqual({ name: "shop-root", suffix: "root" })
    const changes = bodies(restoreChanges(maria, point, "copy", "demo", values))
    const secret = changes.find((b) => b?.kind === "Secret")
    const server = changes.find((b) => b?.kind === "MariaDB")
    expect(secret?.metadata.name).toBe("copy-root")
    expect(at(server, "spec", "rootPasswordSecretKeyRef")).toEqual({
      name: "copy-root",
      key: "password",
      generate: false,
    })
  })

  test("PostgreSQL keeps no Secret of the original", () => {
    expect(keptSecret(base({ engine: "postgresql" }))).toBeUndefined()
  })
})

describe("moving services between the original and the restored database", () => {
  type Env = Service["containers"][number]["env"][number]
  const literal = (name: string, value: string) =>
    ({ name, value, source: { kind: "Literal" } }) as Env
  const fromSecret = (name: string, secret: string, key: string) =>
    ({ name, source: { kind: "Secret", name: secret, key } }) as Env
  const target = (name: string, env: Env[]): Target => ({
    kind: "Deployment",
    name,
    containers: [{ name, env }] as Target["containers"],
  })

  const mongo = (name: string, secret: string) =>
    base({
      engine: "mongodb",
      name,
      connection: {
        host: `${name}-rs0.demo.svc`,
        port: 27017,
        secretName: `${name}-secrets`,
        passwordKey: "p",
      },
      app: { username: "app", database: "app", secretName: secret, passwordKey: "app" },
    })

  test("a Secret variable reads the copy's Secret, and a URL its host; others are left alone", () => {
    const from = mongo("shop", "shop-custom-user-secret")
    const to = mongo("copy", "copy-custom-user-secret")
    const api = target("api", [
      fromSecret("MONGOPASSWORD", "shop-custom-user-secret", "app"),
      literal("MONGO_URL", "mongodb://app:$(MONGOPASSWORD)@shop-rs0.demo.svc:27017/app"),
      literal("PORT", "8080"),
    ])
    expect(pointServices(from, to, [api, target("idle", [literal("X", "y")])])).toEqual([
      {
        op: "env",
        workload: { kind: "Deployment", name: "api" },
        changes: [
          {
            op: "set",
            name: "MONGOPASSWORD",
            valueFrom: { secretName: "copy-custom-user-secret", key: "app" },
          },
          {
            op: "set",
            name: "MONGO_URL",
            value: "mongodb://app:$(MONGOPASSWORD)@copy-rs0.demo.svc:27017/app",
          },
        ],
      },
    ])
  })

  test("the copy knows its source, and the source its copies", () => {
    const shop = mongo("shop", "a")
    const copy = { ...mongo("copy", "b"), restored: { from: "shop", stage: "restored" as const } }
    expect(restoreKin(copy, [shop, copy]).source).toBe(shop)
    expect(restoreKin(shop, [shop, copy]).copies).toEqual([copy])
  })
})
