import { afterAll, beforeAll, describe, expect, test } from "bun:test"

import { DEFAULT_TIME } from "@/lib/backup-time"
import type { Schemas } from "@/api/client"
import { actionOf, describe as describePlan } from "@/components/plan/describe"
import { databaseLink } from "@/lib/place"
import { databaseNodes } from "@/model/database-parts"
import { engineTemplates, postgresTemplate } from "@/test/fixtures"

import {
  backUpNow,
  backUpNowSummary,
  backupKeys,
  backupName,
  backupFieldsUnknown,
  backupsNotes,
  backupsSummary,
  currentTarget,
  isStalled,
  removeBackup,
  turnOffBackups,
  turnOffSummary,
  canBackUpNow,
  commands,
  connectionUri,
  createDatabase,
  databaseAddress,
  DATABASE_LABEL,
  deleteDatabase,
  addPerThreadCaches,
  eventsOf,
  writeBackups,
  nameProblem,
  newBackupTarget,
  newDatabase,
  passwordSecret,
  outside,
  dragonflyArgs,
  dragonflyLeastMemory,
  amountsOf,
  reshapeDatabase,
  startingResources,
  missingTemplate,
  memberOptions,
  unfinishedRequirement,
  versionChoices,
  operatorName,
  creatable,
  asksForBackups,
  rseqNote,
  shellCommand,
  shellPod,
  storageProblem,
  targetProblems,
  type Database,
} from "@/model/databases"
import {
  at,
  backupSchedule,
  echoT,
  eventView,
  list,
  objectKind,
  objectList,
  objectSummary,
  origin,
  pod,
} from "@/test/fixtures"

const templates = [postgresTemplate(), ...engineTemplates()]

const created = (change: Schemas.Change | undefined): unknown => {
  if (change?.op !== "create" || !change.object) throw new Error("expected a create change")
  return change.object
}

const isMap = (v: unknown): v is Record<string, unknown> =>
  v !== null && typeof v === "object" && !Array.isArray(v)

/** `live` with `patch` merged in as a JSON merge patch, as the server merges a spec-only edit. */
function merged(live: unknown, patch: unknown): Record<string, unknown> {
  const out: Record<string, unknown> = isMap(live) ? structuredClone(live) : {}
  for (const [key, value] of Object.entries(patch as Record<string, unknown>)) {
    if (value === null) delete out[key]
    else out[key] = isMap(value) ? merged(out[key], value) : value
  }
  return out
}

const postgres: Database = {
  apiVersion: "postgresql.cnpg.io/v1",
  apiGroup: "postgresql.cnpg.io",
  apiGroupVersion: "v1",
  kind: "Cluster",
  resource: "clusters",
  engine: "postgresql",
  provider: "cloudnative-pg",
  name: "pg",
  status: { health: "ok", word: "ready" },
  conditions: [],
  members: 1,
  ready: 1,
  primary: "pg-1",
  claims: ["pg-1"],
  pods: [],
  origin: {} as Database["origin"],
  connection: {
    host: "pg-rw.shop.svc",
    port: 5432,
    database: "app",
    username: "app",
    secretName: "pg-app",
    usernameKey: "username",
    passwordKey: "password",
  },
  backups: { schedules: [], runs: [], ready: false },
  object: {
    apiVersion: "postgresql.cnpg.io/v1",
    kind: "Cluster",
    metadata: { name: "pg", namespace: "shop", finalizers: ["x"] },
    spec: { instances: 1, plugins: [{ name: "other" }] },
  },
}

const mongo: Database = {
  ...postgres,
  apiVersion: "psmdb.percona.com/v1",
  apiGroup: "psmdb.percona.com",
  kind: "PerconaServerMongoDB",
  resource: "perconaservermongodbs",
  engine: "mongodb",
  provider: "percona-server-mongodb",
  name: "mongo",
  primary: null,
  connection: {
    host: "mongo-rs0.shop.svc",
    port: 27017,
    database: "admin",
    secretName: "mongo-secrets",
    usernameKey: "MONGODB_DATABASE_ADMIN_USER",
    passwordKey: "MONGODB_DATABASE_ADMIN_PASSWORD",
    options: "replicaSet=rs0",
  },
  object: {
    apiVersion: "psmdb.percona.com/v1",
    kind: "PerconaServerMongoDB",
    metadata: { name: "mongo" },
    spec: { replsets: [{ name: "rs0", size: 1 }], backup: { enabled: false, image: "pbm:1" } },
  },
}

/** A `MongoDBCommunity` of MongoDB Controllers for Kubernetes, which Zeabur does not create. */
const community: Database = {
  ...mongo,
  apiVersion: "mongodbcommunity.mongodb.com/v1",
  apiGroup: "mongodbcommunity.mongodb.com",
  kind: "MongoDBCommunity",
  resource: "mongodbcommunity",
  provider: "mongodb-kubernetes",
  version: "8.0.4",
  unmanaged: true,
  connection: {
    host: "mongo-svc.shop.svc",
    port: 27017,
    database: "admin",
    username: "app",
    secretName: "mongo-admin-app",
    usernameKey: "username",
    passwordKey: "password",
    options: "replicaSet=mongo",
  },
  object: {
    apiVersion: "mongodbcommunity.mongodb.com/v1",
    kind: "MongoDBCommunity",
    metadata: { name: "mongo" },
    spec: { members: 3, type: "ReplicaSet", version: "8.0.4" },
  },
}

const target = {
  ...newBackupTarget(),
  endpoint: "http://s3.test:8333",
  bucket: "backups",
  accessKey: "id",
  secretKey: "secret",
}

describe("a new database", () => {
  test("one member on one node; MongoDB asks for three where there are more", () => {
    expect(newDatabase("postgresql", 3).members).toBe(1)
    expect(newDatabase("mongodb", 1, templates).members).toBe(1)
    expect(newDatabase("mongodb", 3, templates).members).toBe(3)
  })

  test("PostgreSQL offers the template's versions and member counts and starts on its default", () => {
    expect(versionChoices("postgresql", templates)).toEqual(["19", "18", "17", "16"])
    expect(memberOptions("postgresql", templates)).toEqual([1, 2, 3, 4, 5])
    expect(newDatabase("postgresql", 1, templates).version).toBe("18")
  })

  test("PostgreSQL waits for a CloudNativePG whose plan has a step left, such as its image catalog", () => {
    const requirement = {
      capability: "databases",
      component: "cloudnative-pg",
      name: "CloudNativePG",
      state: "installed",
    } as const
    const withCnpg = [postgresTemplate({ requires: [requirement] })]
    const cnpg = (unstarted?: string[]): Schemas.Installation => ({
      component: "cloudnative-pg",
      displayName: "CloudNativePG",
      running: true,
      source: "zeabur",
      ...(unstarted ? { unstarted } : {}),
    })
    expect(unfinishedRequirement("postgresql", withCnpg, [cnpg(["image-catalog"])])).toEqual(
      requirement,
    )
    expect(unfinishedRequirement("postgresql", withCnpg, [cnpg()])).toBeUndefined()
    expect(unfinishedRequirement("postgresql", withCnpg, undefined)).toBeUndefined()
  })

  test("PostgreSQL is the catalogue template, with the form's values as its inputs", () => {
    const form = { ...newDatabase("postgresql", 1, templates), name: "db", version: "17" }
    expect(createDatabase(form, templates)).toEqual([
      {
        op: "template",
        template: "postgresql",
        revision: "r1",
        inputs: {
          name: "db",
          version: "17",
          members: "1",
          storage: "5Gi",
        },
      },
    ])
    expect(() => createDatabase(form, [])).toThrow()
  })

  test("a chosen storage class goes where each operator reads it", () => {
    const pg = { ...newDatabase("postgresql", 1, templates), storageClass: "longhorn" }
    expect(createDatabase(pg, templates)[0]).toMatchObject({ inputs: { storageClass: "longhorn" } })
    const [mongo] = createDatabase(
      { ...newDatabase("mongodb", 3, templates), storageClass: "local-path" },
      templates,
    )
    expect(at(created(mongo), "spec", "replsets", 0, "volumeSpec")).toEqual({
      persistentVolumeClaim: {
        storageClassName: "local-path",
        resources: { requests: { storage: "10Gi" } },
      },
    })
  })

  test("a MongoDB replica set under three members says so, and is never sharded", () => {
    const [one] = createDatabase(newDatabase("mongodb", 1, templates), templates)
    const spec = at(created(one), "spec")
    expect(at(spec, "unsafeFlags")).toEqual({ replsetSize: true })
    expect(at(spec, "sharding")).toEqual({ enabled: false })
    expect(at(spec, "users")).toEqual([
      { name: "app", db: "app", roles: [{ name: "readWrite", db: "app" }] },
    ])
    const [three] = createDatabase(newDatabase("mongodb", 3, templates), templates)
    expect(at(created(three), "spec", "unsafeFlags")).toBeUndefined()
  })

  test("a MongoDB names its users Secret, so it is not the operator's shared default", () => {
    const [change] = createDatabase(
      { ...newDatabase("mongodb", 3, templates), name: "mongo" },
      templates,
    )
    expect(at(created(change), "spec", "secrets")).toEqual({ users: "mongo-secrets" })
  })

  test("a MongoDB takes its data volumes with it when deleted", () => {
    const [change] = createDatabase(
      { ...newDatabase("mongodb", 3, templates), name: "mongo" },
      templates,
    )
    expect(at(created(change), "metadata")).toEqual({
      name: "mongo",
      finalizers: ["percona.com/delete-psmdb-pvc"],
      labels: { "zeabur.com/database": "mongo" },
    })
  })

  test("names are DNS labels short enough for what the operators derive", () => {
    expect(nameProblem("", [])).toBe("empty")
    expect(nameProblem("Pg", [])).toBe("invalid")
    expect(nameProblem("1pg", [])).toBe("invalid")
    expect(nameProblem("a".repeat(31), [])).toBe("long")
    expect(nameProblem("pg", ["pg"])).toBe("taken")
    expect(nameProblem("pg-main", [])).toBeUndefined()
  })

  test("a new database starts from its template's CPU, memory and disk", () => {
    expect(startingResources("mysql", templates)).toEqual({
      requests: { cpu: "100m", memory: "512Mi" },
      limits: { cpu: "1", memory: "1Gi" },
    })
    expect(startingResources("mongodb", templates)).toEqual({
      requests: { cpu: "100m", memory: "1Gi" },
      limits: { cpu: "1", memory: "1Gi" },
    })
    expect(newDatabase("mariadb", 1, templates).storage).toBe("10Gi")
    const maria = objects(createDatabase(newDatabase("mariadb", 1, templates), templates)).find(
      (o) => at(o, "kind") === "MariaDB",
    )
    expect(at(maria, "spec", "resources")).toEqual(startingResources("mariadb", templates))
  })

  test("without the engine's template the form has no starting values to offer", () => {
    expect(missingTemplate("mongodb", [])).toBe(true)
    expect(missingTemplate("mongodb", templates)).toBe(false)
    expect(newDatabase("mongodb", 1).storage).toBe("")
  })
})

const mongodEnv = (changes: unknown[]) =>
  (changes[0] as { object: { spec: { replsets: { env?: unknown }[] } } }).object.spec.replsets[0]
    ?.env

describe("MongoDB 8 memory setting", () => {
  test("a new MongoDB 8 keeps rseq in glibc; MongoDB 7 is left alone", () => {
    const eight = createDatabase(
      { ...newDatabase("mongodb", 1, templates), version: "8.0" },
      templates,
    )
    expect(mongodEnv(eight)).toEqual([{ name: "GLIBC_TUNABLES", value: "glibc.pthread.rseq=1" }])
    const seven = createDatabase(
      { ...newDatabase("mongodb", 1, templates), version: "7.0" },
      templates,
    )
    expect(mongodEnv(seven)).toBeUndefined()
  })

  const eight = { ...mongo, version: "8.0.32-14" }

  test("an existing MongoDB 8 without the setting gets a fix that adds it", () => {
    expect(rseqNote(eight)).toBe("missing")
    expect(rseqNote({ ...mongo, version: "7.0.43-23" })).toBeUndefined()
    const [change] = addPerThreadCaches(eight) as { yaml: string }[]
    const patch = JSON.parse(change?.yaml ?? "{}").spec
    const spec = merged((eight.object as { spec: unknown }).spec, patch)
    const fixed = { ...eight, object: { spec } }
    expect(rseqNote(fixed)).toBe("set")
  })

  test("a MongoDB 8 that Zeabur did not create gets no note", () => {
    expect(rseqNote(community)).toBeUndefined()
  })

  test("the fix keeps other glibc tunables", () => {
    const tuned = structuredClone(eight)
    const spec = at(tuned.object, "spec")
    const replsets = list(at(spec, "replsets"))
    const first = replsets[0]
    if (!isMap(first)) throw new Error("expected a replica set")
    replsets[0] = {
      ...first,
      env: [{ name: "GLIBC_TUNABLES", value: "glibc.malloc.arena_max=2:glibc.pthread.rseq=0" }],
    }
    const [change] = addPerThreadCaches(tuned) as { yaml: string }[]
    const env = JSON.parse(change?.yaml ?? "{}").spec.replsets[0].env
    expect(env).toEqual([
      { name: "GLIBC_TUNABLES", value: "glibc.malloc.arena_max=2:glibc.pthread.rseq=1" },
    ])
  })
})

describe("backups", () => {
  test("a target needs an endpoint, a bucket, both keys and a sensible retention", () => {
    expect(targetProblems(newBackupTarget())).toEqual(["endpoint", "bucket", "keys"])
    expect(targetProblems(target)).toEqual([])
    expect(targetProblems({ ...target, keepDays: 0 })).toEqual(["keep"])
  })

  test("PostgreSQL: keys, an ObjectStore, the plugin added to the cluster, then the schedule", () => {
    const changes = writeBackups(postgres, { ...target, path: "/shop/", region: "garage" })
    expect(changes.map((c) => c.op)).toEqual(["create", "create", "edit", "create"])
    const secret = created(changes[0])
    const store = created(changes[1])
    const edit = changes[2]
    const schedule = created(changes[3])
    if (edit?.op !== "edit") throw new Error("expected an edit")
    expect(secret).toMatchObject({
      kind: "Secret",
      metadata: { name: "pg-backups-s3" },
      stringData: { ACCESS_KEY_ID: "id", ACCESS_SECRET_KEY: "secret", REGION: "garage" },
    })
    expect(at(store, "spec")).toMatchObject({
      retentionPolicy: "7d",
      configuration: {
        destinationPath: "s3://backups/shop",
        endpointURL: "http://s3.test:8333",
        s3Credentials: { region: { name: "pg-backups-s3", key: "REGION" } },
      },
    })
    expect(edit.resource).toEqual({
      group: "postgresql.cnpg.io",
      version: "v1",
      resource: "clusters",
    })
    const edited = JSON.parse(edit.yaml)
    expect(edited.metadata).toEqual({ name: "pg" })
    expect(edited.spec.plugins).toEqual([
      { name: "other" },
      {
        name: "barman-cloud.cloudnative-pg.io",
        isWALArchiver: true,
        parameters: { barmanObjectName: "pg-backups" },
      },
    ])
    expect(at(schedule, "spec")).toMatchObject({
      schedule: "0 0 3 * * *",
      cluster: { name: "pg" },
      method: "plugin",
    })
    expect(at(postgres.object, "spec", "plugins")).toEqual([{ name: "other" }])
  })

  test("PostgreSQL: a backup's sidecar has a CPU limit and compresses with snappy", () => {
    const store = created(writeBackups(postgres, target)[1])
    const resources = at(store, "spec", "instanceSidecarConfiguration", "resources")
    expect(at(resources, "requests", "cpu")).toBeString()
    expect(at(resources, "requests", "memory")).toBeString()
    expect(at(resources, "limits", "cpu")).toBeString()
    expect(at(resources, "limits", "memory")).toBeString()
    expect(at(store, "spec", "configuration")).toMatchObject({
      wal: { compression: "snappy" },
      data: { compression: "snappy" },
    })
  })

  test("MongoDB: keys, and the storage and a weekly task in the cluster's own spec", () => {
    const changes = writeBackups(mongo, {
      ...target,
      time: { ...DEFAULT_TIME, weekly: true },
      keepDays: 30,
    })
    expect(changes.map((c) => c.op)).toEqual(["create", "edit"])
    const patch = JSON.parse((changes[1] as { yaml: string }).yaml).spec
    const edited = merged((mongo.object as { spec: unknown }).spec, patch)
    expect(edited.backup).toEqual({
      enabled: true,
      image: "pbm:1",
      storages: {
        backups: {
          type: "s3",
          s3: {
            bucket: "backups",
            prefix: "mongo",
            endpointUrl: "http://s3.test:8333",
            region: "us-east-1",
            credentialsSecret: "mongo-backups-s3",
            forcePathStyle: true,
          },
        },
      },
      tasks: [
        {
          name: "scheduled",
          enabled: true,
          schedule: "0 3 * * 0",
          storageName: "backups",
          type: "logical",
          retention: { type: "count", count: 5, deleteFromStorage: true },
        },
      ],
    })
    expect(edited.replsets).toEqual([{ name: "rs0", size: 1 }])
  })

  test("back up now names the cluster and the plugin or the storage", () => {
    const now = new Date("2026-10-22T08:09:10.123Z")
    expect(backupName("pg", now)).toBe("pg-20261022-080910")
    expect(backUpNow(postgres, now)).toEqual([
      {
        op: "create",
        object: {
          apiVersion: "postgresql.cnpg.io/v1",
          kind: "Backup",
          metadata: { name: "pg-20261022-080910", labels: { "zeabur.com/database": "pg" } },
          spec: {
            cluster: { name: "pg" },
            method: "plugin",
            pluginConfiguration: { name: "barman-cloud.cloudnative-pg.io" },
          },
        },
      },
    ])
    const [mongoBackup] = backUpNow(mongo, now)
    expect(at(created(mongoBackup), "spec")).toEqual({
      clusterName: "mongo",
      storageName: "backups",
      type: "logical",
    })
  })
})

describe("connecting", () => {
  test("a hidden password is a marked placeholder, a given one is in the string", () => {
    expect(connectionUri(postgres)).toBe("postgresql://app:<password>@pg-rw.shop.svc:5432/app")
    expect(connectionUri(postgres, "s3cret")).toBe(
      "postgresql://app:s3cret@pg-rw.shop.svc:5432/app",
    )
    expect(connectionUri(mongo, "p@ss")).toBe(
      "mongodb://<username>:p%40ss@mongo-rs0.shop.svc:27017/admin?replicaSet=rs0",
    )
  })

  test("from outside the cluster: forward a local port, read the Secret, connect locally", () => {
    expect(outside("shop", postgres)).toEqual({
      forward: "kubectl -n shop port-forward svc/pg-rw 15432:5432",
      localPort: 15432,
      reads: [
        {
          label: "password",
          command:
            "kubectl -n shop get secret pg-app -o go-template='{{.data.password | base64decode}}'",
        },
      ],
      uri: "postgresql://app:<password>@127.0.0.1:15432/app",
    })
  })

  test("from outside: a MongoDB string reaches the one member directly", () => {
    const steps = outside("shop", mongo)
    expect(steps.forward).toBe("kubectl -n shop port-forward svc/mongo-rs0 37017:27017")
    expect(steps.uri).toBe(
      "mongodb://<username>:<password>@127.0.0.1:37017/admin?directConnection=true",
    )
  })

  test("from outside: a user name only in the Secret is read too, an odd key through index", () => {
    const c = { ...postgres.connection, username: null, usernameKey: "user-name" }
    const steps = outside("shop", { ...postgres, connection: c })
    expect(steps.reads.map((r) => r.label)).toEqual(["username", "password"])
    expect(steps.reads[0]?.command).toBe(
      `kubectl -n shop get secret pg-app -o go-template='{{index .data "user-name" | base64decode}}'`,
    )
  })

  test("from outside: a Dragonfly without a Secret takes no password", () => {
    const cache: Database = {
      ...postgres,
      engine: "dragonfly",
      connection: { host: "cache.shop.svc", port: 6379, secretName: "", passwordKey: "password" },
    }
    expect(outside("shop", cache)).toMatchObject({
      forward: "kubectl -n shop port-forward svc/cache 16379:6379",
      reads: [],
      uri: "redis://127.0.0.1:16379",
    })
  })

  test("kubectl commands for the object and a shell in the primary", () => {
    expect(commands("shop", postgres)).toEqual({
      describe: "kubectl get clusters.postgresql.cnpg.io pg -n shop -o wide",
      shell: "kubectl exec -it -n shop pg-1 -c postgres -- psql app",
    })
    expect(commands("shop", mongo).shell).toStartWith(
      "kubectl exec -it -n shop mongo-rs0-0 -c mongod -- bash -c 'mongosh",
    )
  })
})

describe("the database's own object", () => {
  test("is its operator's custom resource", () => {
    expect(databaseAddress(postgres)).toEqual({
      group: "postgresql.cnpg.io",
      version: "v1",
      resource: "clusters",
      name: "pg",
    })
    expect(databaseAddress(mongo)).toEqual({
      group: "psmdb.percona.com",
      version: "v1",
      resource: "perconaservermongodbs",
      name: "mongo",
    })
  })
})

describe("a terminal in the database", () => {
  test("starts the engine's shell", () => {
    expect(shellCommand(postgres)).toEqual(["psql", "app"])
    expect(shellCommand(mongo).slice(0, 2)).toEqual(["bash", "-c"])
    expect(shellCommand(mongo)[2]).toStartWith("mongosh -u")
  })

  test("opens mongosh in the first member of a MongoDBCommunity, which holds no password", () => {
    expect(shellPod(community)).toBe("mongo-0")
    expect(shellCommand(community)).toEqual(["mongosh", "--port", "27017"])
    expect(connectionUri(community)).toBe(
      "mongodb://app:<password>@mongo-svc.shop.svc:27017/admin?replicaSet=mongo",
    )
  })

  test("opens mongosh on the port a MongoDBCommunity's members listen on", () => {
    const moved = { ...community, connection: { ...community.connection, port: 27018 } }
    expect(shellCommand(moved)).toEqual(["mongosh", "--port", "27018"])
    expect(commands("shop", moved).shell).toBe(
      "kubectl exec -it -n shop mongo-0 -c mongod -- mongosh --port 27018",
    )
  })

  test("opens mongosh over TLS with MCK's CA when a MongoDBCommunity's members need TLS", () => {
    const tls = {
      ...community,
      connection: { ...community.connection, options: "replicaSet=mongo&tls=true" },
    }
    expect(shellCommand(tls)).toEqual([
      "bash",
      "-c",
      "exec mongosh --port 27017 --tls --tlsCAFile /var/lib/tls/ca/*.pem --tlsAllowInvalidHostnames",
    ])
  })
})

describe("operator names", () => {
  test("name MongoDB Controllers for Kubernetes apart from the Percona Operator", () => {
    const operator = (module: string) =>
      ({
        engine: "mongodb",
        module,
        error: { code: 403, reason: "Forbidden", message: "forbidden" },
      }) as Schemas.DatabaseOperator
    expect(operatorName(operator("percona-server-mongodb"))).toBe("MongoDB")
    expect(operatorName(operator("mongodb-kubernetes"))).toBe("MongoDB Controllers for Kubernetes")
  })

  test("leave an operator whose databases Zeabur does not create out of creating", () => {
    const operators = [
      { engine: "mongodb", module: "mongodb-kubernetes", unmanaged: true },
      { engine: "mongodb", module: "percona-server-mongodb" },
    ] as Schemas.DatabaseOperator[]
    expect(creatable(operators).map((o) => o.module)).toEqual(["percona-server-mongodb"])
  })
})

describe("a database Zeabur did not create beside one of the same engine and name", () => {
  test("has its own address and graph node", () => {
    expect(databaseLink("shop", mongo).params.engine).toBe("mongodb")
    expect(databaseLink("shop", community).params.engine).toBe("mongodb-kubernetes")
    const ids = databaseNodes([mongo, community]).map((n) => n.id)
    expect(new Set(ids).size).toBe(2)
  })
})

describe("asking for backups", () => {
  test("happens only for a database Zeabur can back up", () => {
    expect(asksForBackups(mongo)).toBe(true)
    expect(asksForBackups(community)).toBe(false)
  })
})

describe("events", () => {
  const event = (kind: string, name: string) => eventView({ regarding: origin(kind, name) })
  test("are those about the object, its members and their volumes", () => {
    const withPods = { ...postgres, pods: [pod({ name: "pg-1" })] }
    const events = [
      event("Cluster", "pg"),
      event("Cluster", "other"),
      event("Pod", "pg-1"),
      event("Pod", "pg-2"),
      event("PersistentVolumeClaim", "pg-1"),
      event("Deployment", "pg"),
    ]
    const shown = eventsOf(events, withPods).map((e) => `${e.regarding?.kind}/${e.regarding?.name}`)
    expect(shown).toEqual(["Cluster/pg", "Pod/pg-1", "PersistentVolumeClaim/pg-1"])
  })
})

describe("reshaping", () => {
  test("a volume grows and does not shrink", () => {
    expect(storageProblem("5Gi", "10Gi")).toBeUndefined()
    expect(storageProblem("5Gi", "5120Mi")).toBeUndefined()
    expect(storageProblem("5Gi", "1Gi")).toBe("shrink")
    expect(storageProblem("5Gi", "five")).toBe("invalid")
    expect(storageProblem(null, "1Gi")).toBeUndefined()
  })

  test("PostgreSQL's instances, resources and storage are the Cluster's spec", () => {
    const resources = {
      requests: { cpu: "500m", memory: "1Gi" },
      limits: { cpu: "2", memory: "1Gi" },
    }
    const [edit] = reshapeDatabase(postgres, { members: 3, resources, storage: "10Gi" })
    expect(edit).toMatchObject({
      op: "edit",
      resource: { group: "postgresql.cnpg.io", version: "v1", resource: "clusters" },
      name: "pg",
    })
    const spec = JSON.parse((edit as { yaml: string }).yaml).spec
    expect(spec.instances).toBe(3)
    expect(spec.resources).toEqual(resources)
    expect(spec.storage).toEqual({ size: "10Gi" })
    expect(spec).not.toHaveProperty("plugins")
  })

  test("MongoDB's are the first replica set's, with the flags the operator asks for", () => {
    const grown = structuredClone({ ...mongo, storage: "2Gi" })
    const live = (grown.object as { spec: Record<string, unknown> }).spec
    live.unsafeFlags = { replsetSize: true }
    const [edit] = reshapeDatabase(grown, { members: 3, storage: "4Gi" })
    const spec = merged(live, JSON.parse((edit as { yaml: string }).yaml).spec)
    expect(list(spec.replsets)[0]).toMatchObject({
      name: "rs0",
      size: 3,
      volumeSpec: { persistentVolumeClaim: { resources: { requests: { storage: "4Gi" } } } },
    })
    expect(spec.enableVolumeExpansion).toBe(true)
    expect(spec.unsafeFlags).toBeUndefined()
    const [one] = reshapeDatabase({ ...mongo, storage: "2Gi" }, { members: 1, storage: "2Gi" })
    const single = JSON.parse((one as { yaml: string }).yaml).spec
    expect(single.unsafeFlags).toEqual({ replsetSize: true })
    expect(single.enableVolumeExpansion).toBeUndefined()
  })

  test("deleting removes the operator's object", () => {
    expect(deleteDatabase(mongo)).toEqual([
      {
        op: "delete",
        resource: { group: "psmdb.percona.com", version: "v1", resource: "perconaservermongodbs" },
        name: "mongo",
        owned: true,
      },
    ])
  })

  test("everything Zeabur makes for a database carries its name as a label", () => {
    const labels = (changes: ReturnType<typeof createDatabase>) =>
      changes.map((c) =>
        c.op === "create" || c.op === "copyS3Keys"
          ? at(created(c), "metadata", "labels", DATABASE_LABEL)
          : "edit",
      )
    const mysql = createDatabase({ ...newDatabase("mysql", 1, templates), name: "shop" }, templates)
    expect(labels(mysql).every((l) => l === "shop")).toBe(true)
    const target = {
      ...newBackupTarget(),
      endpoint: "https://s3.test",
      bucket: "b",
      accessKey: "a",
      secretKey: "s",
    }
    for (const changes of [writeBackups(postgres, target), backUpNow(postgres, new Date())])
      expect(
        labels(changes)
          .filter((l) => l !== "edit")
          .every((l) => l === "pg"),
      ).toBe(true)
  })
})

const objects = (changes: ReturnType<typeof createDatabase>) =>
  changes.map((c): unknown => (c.op === "create" ? c.object : {}))

describe("MySQL, MariaDB and Dragonfly", () => {
  test("MySQL is a MOCO cluster whose every container passes the restricted standard", () => {
    const form = { ...newDatabase("mysql", 3, templates), storageClass: "fast" }
    expect(form.members).toBe(3)
    const [, cluster] = objects(createDatabase(form, templates))
    expect(at(cluster, "kind")).toBe("MySQLCluster")
    const pod = at(cluster, "spec", "podTemplate", "spec")
    expect(at(pod, "securityContext")).toMatchObject({ runAsNonRoot: true, runAsUser: 10000 })
    expect(at(pod, "containers", 0)).toMatchObject({
      name: "mysqld",
      securityContext: { allowPrivilegeEscalation: false, capabilities: { drop: ["ALL"] } },
    })
    expect(
      list(at(cluster, "spec", "podTemplate", "overwriteContainers")).map((c) => at(c, "name")),
    ).toEqual(["agent", "moco-init", "slow-log"])
    expect(at(cluster, "spec", "volumeClaimTemplates", 0, "spec", "storageClassName")).toBe("fast")
  })

  test("MySQL gets an app database and user from a Job that reads the passwords from Secrets", () => {
    const changes = objects(createDatabase(newDatabase("mysql", 1, templates), templates))
    expect(
      changes.map((o) => `${String(at(o, "kind"))}/${String(at(o, "metadata", "name"))}`),
    ).toEqual(["Secret/mysql-app", "MySQLCluster/mysql", "Job/mysql-app-setup"])
    expect(at(changes[1], "metadata", "annotations")).toEqual({
      "zeabur.com/app-database": "app",
      "zeabur.com/app-secret": "mysql-app",
    })
    const setup = at(changes[2], "spec", "template", "spec", "containers", 0)
    expect(list(at(setup, "env")).map((e) => at(e, "name"))).toEqual([
      "HOST",
      "WRITABLE_PASSWORD",
      "APP_PASSWORD",
    ])
    expect(at(setup, "securityContext")).toMatchObject({ allowPrivilegeEscalation: false })
  })

  test("MariaDB and Dragonfly get their passwords in Secrets Zeabur makes first", () => {
    const maria = objects(
      createDatabase({ ...newDatabase("mariadb", 3, templates), members: 2 }, templates),
    )
    expect(
      maria.map((o) => `${String(at(o, "kind"))}/${String(at(o, "metadata", "name"))}`),
    ).toEqual(["Secret/mariadb-root", "Secret/mariadb-app", "MariaDB/mariadb"])
    expect(at(maria[2], "spec")).toMatchObject({
      replication: { enabled: true },
      passwordSecretKeyRef: { name: "mariadb-app", key: "password", generate: false },
      podSecurityContext: { runAsNonRoot: true },
    })
    const cache = objects(createDatabase(newDatabase("dragonfly", 1, templates), templates))
    expect(at(cache[0], "stringData")).toBeUndefined()
    expect(at(cache[1], "spec", "authentication", "passwordFromSecret", "name")).toBe(
      "dragonfly-auth",
    )
    expect(
      at(
        cache[1],
        "spec",
        "snapshot",
        "persistentVolumeClaimSpec",
        "resources",
        "requests",
        "storage",
      ),
    ).toBe("2Gi")
  })

  test("a password Secret holds no password: Zeabur makes it at apply", () => {
    expect(passwordSecret("cache-auth")).toMatchObject({
      generate: { password: { bytes: 18, encoding: "base64url" } },
    })
    expect(at(created(passwordSecret("cache-auth")), "stringData")).toBeUndefined()
  })

  const as = (engine: Database["engine"], kind: string, resource: string, spec = {}) =>
    ({
      ...postgres,
      engine,
      kind,
      resource,
      name: "db",
      storage: "5Gi",
      storageClass: "fast",
      object: { kind, metadata: { name: "db" }, spec },
    }) satisfies Database

  test("MySQL backs up through a BackupPolicy the cluster names, with its keys as AWS variables", () => {
    const changes = writeBackups(as("mysql", "MySQLCluster", "mysqlclusters"), target)
    const [, keys, policy, edit] = changes
    expect(keys?.op === "create" && keys.object?.stringData).toMatchObject({
      AWS_ACCESS_KEY_ID: "id",
      AWS_REGION: "us-east-1",
    })
    expect(policy?.op === "create" && policy.object?.spec).toMatchObject({
      schedule: "0 3 * * *",
      jobConfig: {
        serviceAccountName: "db-backup",
        bucketConfig: { bucketName: "backups", endpointURL: "http://s3.test:8333" },
        envFrom: [{ secretRef: { name: "db-backups-s3" } }],
        threads: 2,
        cpu: "500m",
        memory: "1Gi",
      },
    })
    expect(edit?.op === "edit" && JSON.parse(edit.yaml).spec.backupPolicyName).toBe("db-backups")
    expect(canBackUpNow("mysql")).toBe(false)
  })

  test("MOCO's jobs run as a ServiceAccount of their own, whose token MOCO's Role needs", () => {
    const [account, , policy] = writeBackups(as("mysql", "MySQLCluster", "mysqlclusters"), target)
    const made = (change: unknown) => (change as { object: Record<string, never> }).object
    expect(made(account)).toMatchObject({
      kind: "ServiceAccount",
      metadata: { name: "db-backup" },
    })
    expect(made(account)).not.toHaveProperty("automountServiceAccountToken")
    expect(made(policy)).toMatchObject({ spec: { jobConfig: { serviceAccountName: "db-backup" } } })
  })

  test("MariaDB backs up through a scheduled Backup, and on demand to the same bucket", () => {
    const maria = as("mariadb", "MariaDB", "mariadbs", {
      podMetadata: { labels: { "templates.zeabur.com/template": "wordpress" } },
    })
    const backupPods = {
      podMetadata: {
        labels: {
          "app.kubernetes.io/component": "backup",
          "templates.zeabur.com/template": "wordpress",
        },
      },
    }
    const [, backup] = writeBackups(maria, { ...target, keepDays: 3 })
    expect(backup?.op === "create" && backup.object?.spec).toMatchObject({
      schedule: { cron: "0 3 * * *" },
      maxRetention: "72h",
      storage: {
        s3: { bucket: "backups", prefix: "db", endpoint: "s3.test:8333", tls: { enabled: false } },
      },
      ...backupPods,
    })
    const now = backUpNow(
      {
        ...maria,
        backups: {
          ...maria.backups,
          store: {
            name: "db-scheduled",
            destination: "s3://backups/db",
            endpoint: "https://s3.test",
            region: "eu",
            secretName: "db-backups-s3",
            inUse: true,
          },
        },
      },
      new Date("2026-10-23T01:02:03Z"),
    )
    expect(now[0]?.op === "create" && now[0].object?.spec).toMatchObject({
      mariaDbRef: { name: "db" },
      storage: { s3: { bucket: "backups", prefix: "db", region: "eu", tls: { enabled: true } } },
      ...backupPods,
    })
  })

  test("a new Dragonfly gets threads and maxmemory that fit its limits", () => {
    {
      const form = newDatabase("dragonfly", 1, templates)
      const args = list(at(objects(createDatabase(form, templates))[1], "spec", "args")).filter(
        (a) => typeof a === "string",
      )
      const threads = Number(args.find((a) => a.startsWith("--proactor_threads="))?.split("=")[1])
      const maxmemory = Number(args.find((a) => a.startsWith("--maxmemory="))?.match(/\d+/)?.[0])
      expect(maxmemory).toBe(threads * 256)
      expect(args).toContain("--version_check=false")
      expect(maxmemory).toBeLessThan(384)
    }
  })

  test("a CPU limit sets Dragonfly's threads, so its memory limit must hold 320 MiB for each", () => {
    expect(dragonflyLeastMemory({ cpu: "4" })).toBe("1280Mi")
    expect(dragonflyLeastMemory({ cpu: "1500m" })).toBe("640Mi")
    expect(dragonflyLeastMemory({ memory: "1Gi" })).toBeUndefined()
  })

  test("amounts read a quantity the object holds as a number", () => {
    const cache = as("dragonfly", "Dragonfly", "dragonflies", {})
    const amounts = amountsOf({
      ...cache,
      resources: { requests: { cpu: 0.5 }, limits: { cpu: 1, memory: "384Mi" } },
    } as typeof cache)
    expect(amounts).toEqual({
      cpuRequest: "0.5",
      cpuLimit: "1",
      memoryRequest: "",
      memoryLimit: "384Mi",
    })
  })

  test("a Dragonfly without a CPU limit gets threads from its memory", () => {
    expect(dragonflyArgs({ memory: "1Gi" })).toContain("--proactor_threads=3")
    expect(dragonflyArgs({ memory: "300Mi" })).toContain("--proactor_threads=1")
  })

  test("resizing a Dragonfly recomputes its threads and keeps other flags", () => {
    const cache = as("dragonfly", "Dragonfly", "dragonflies", {
      args: ["--proactor_threads=1", "--maxmemory=256mb", "--cluster_mode=emulated"],
    })
    const [edit] = reshapeDatabase(cache, {
      members: 1,
      resources: {
        requests: { cpu: "1", memory: "512Mi" },
        limits: { cpu: "4", memory: "1280Mi" },
      },
      storage: "2Gi",
    })
    const spec = edit?.op === "edit" ? JSON.parse(edit.yaml).spec : {}
    expect(spec.args).toEqual([
      "--cluster_mode=emulated",
      "--proactor_threads=4",
      "--maxmemory=1024mb",
      "--version_check=false",
    ])
  })

  test("reshaping MySQL changes mysqld's resources and the data claim template", () => {
    const mysql = as("mysql", "MySQLCluster", "mysqlclusters", {
      replicas: 1,
      podTemplate: { spec: { containers: [{ name: "mysqld", image: "m" }] } },
      volumeClaimTemplates: [{ metadata: { name: "mysql-data" }, spec: { resources: {} } }],
    })
    const resources = { requests: { cpu: "500m", memory: "1Gi" }, limits: { memory: "2Gi" } }
    const [edit] = reshapeDatabase(mysql, { members: 3, resources, storage: "8Gi" })
    const spec = edit?.op === "edit" ? JSON.parse(edit.yaml).spec : {}
    expect(spec.replicas).toBe(3)
    expect(spec.podTemplate.spec.containers[0]).toMatchObject({
      image: "m",
      resources,
    })
    expect(spec.volumeClaimTemplates[0].spec.resources.requests.storage).toBe("8Gi")
  })

  test("Dragonfly's terminal signs in with the password the operator gives the server", () => {
    const cache = as("dragonfly", "Dragonfly", "dragonflies")
    expect(commands("shop", { ...cache, primary: "db-1" }).shell).toBe(
      `kubectl exec -it -n shop db-1 -c dragonfly -- sh -c 'REDISCLI_AUTH="$DFLY_requirepass" exec redis-cli'`,
    )
  })
})

describe("the review of a backup form", () => {
  const t = echoT
  const empty = { objects: [], impact: [], warnings: [] }
  const zone = process.env.TZ
  beforeAll(() => {
    process.env.TZ = "Asia/Taipei"
  })
  afterAll(() => {
    process.env.TZ = zone
  })

  test("says the schedule in both zones, the bucket, the keys and the restart instead of the objects", () => {
    const ask = {
      changes: writeBackups(postgres, target),
      summary: backupsSummary(t, postgres, target),
    }
    expect(describePlan(t, ask, empty, () => undefined).lines).toEqual([
      "db.backup.said(pg, backupTime.both(backupTime.daily(11:00), backupTime.utc(, 03:00)), s3://backups/pg (http://s3.test:8333))",
      "db.backup.saidKeep(7)",
      "db.backup.saidKeys(pg-backups-s3)",
      "db.backup.saidRestart(pg)",
    ])
    expect(actionOf(t, ask)).toBe("db.backup.setUp")
  })

  test("a backup now names the bucket it goes to", () => {
    const stored = {
      ...postgres,
      backups: { ...postgres.backups, store: { destination: "s3://backups/pg" } },
    } as Database
    expect(backUpNowSummary(t, stored)).toEqual({
      lines: ["db.backup.saidNow(pg, s3://backups/pg)"],
      action: "db.backup.now",
    })
  })
})

describe("a stalled backup", () => {
  const started = "2026-11-22T02:00:00Z"
  const run = { name: "pg-1", outcome: "running", startedAt: started } as Schemas.BackupRun
  const at = (minutes: number) => Date.parse(started) + minutes * 60_000

  test("a PostgreSQL backup is stalled after an hour and one that just started is not", () => {
    expect(isStalled(postgres, run, at(59))).toBe(false)
    expect(isStalled(postgres, run, at(61))).toBe(true)
  })

  test("a finished backup and another engine's are never stalled", () => {
    expect(isStalled(postgres, { ...run, outcome: "succeeded" }, at(600))).toBe(false)
    expect(isStalled({ ...postgres, engine: "mongodb" }, run, at(600))).toBe(false)
  })

  test("removing it deletes its Backup object and nothing else", () => {
    expect(removeBackup(run)).toEqual([
      {
        op: "delete",
        resource: { group: "postgresql.cnpg.io", version: "v1", resource: "backups" },
        name: "pg-1",
      },
    ])
  })
})

describe("changing backups", () => {
  const t = echoT
  const store = (name: string, more = {}) => ({
    name,
    secretName: "db-backups-s3",
    destination: "s3://backups/db",
    endpoint: "http://s3.test:8333",
    inUse: true,
    ...more,
  })
  const schedule = (name: string, cron: string, paused = false) =>
    backupSchedule({ name: `shop/${name}`, cron, paused })
  const on = (
    engine: Database["engine"],
    resource: string,
    spec: Record<string, unknown>,
    backups: Partial<Database["backups"]>,
  ) =>
    ({
      ...postgres,
      engine,
      resource,
      name: "db",
      origin: { ...origin("Cluster", "db"), namespace: "shop" },
      backups: { schedules: [], runs: [], ready: true, ...backups },
      object: { metadata: { name: "db", namespace: "shop" }, spec },
    }) satisfies Database
  const kept = { ...target, accessKey: "", secretKey: "" }
  const edits = (changes: ReturnType<typeof writeBackups>) =>
    Object.fromEntries(
      changes.flatMap((c) => (c.op === "edit" ? [[c.name, JSON.parse(c.yaml)]] : [])),
    )

  const pg = on(
    "postgresql",
    "clusters",
    {
      plugins: [
        {
          name: "barman-cloud.cloudnative-pg.io",
          isWALArchiver: true,
          parameters: { barmanObjectName: "db-backups" },
        },
      ],
    },
    {
      store: store("db-backups", { retention: "7d" }),
      schedules: [schedule("db-scheduled", "0 0 3 * * *")],
    },
  )

  test("the form starts as the backups are, without the keys", () => {
    expect(currentTarget(pg)).toMatchObject({
      endpoint: "http://s3.test:8333",
      bucket: "backups",
      path: "db",
      time: DEFAULT_TIME,
      keepDays: 7,
      accessKey: "",
      secretKey: "",
    })
    expect(writeBackups(pg, currentTarget(pg), true)).toEqual([])
  })

  test("PostgreSQL: a new schedule and retention edit the ObjectStore and the schedule only", () => {
    const changed = edits(
      writeBackups(pg, { ...kept, time: { ...DEFAULT_TIME, weekly: true }, keepDays: 30 }, true),
    )
    expect(changed["db-backups"].spec.retentionPolicy).toBe("30d")
    expect(changed["db-scheduled"].spec.schedule).toBe("0 0 3 * * 0")
    expect(changed).not.toHaveProperty("db")
    expect(changed).not.toHaveProperty("db-backups-s3")
  })

  test("PostgreSQL: new keys are set in the Secret, which keeps its region", () => {
    const changes = writeBackups(pg, { ...kept, accessKey: "new", secretKey: "s" }, true)
    expect(changes).toEqual([
      {
        op: "data",
        kind: "Secret",
        name: "db-backups-s3",
        changes: [
          { op: "set", key: "ACCESS_KEY_ID", value: "new" },
          { op: "set", key: "ACCESS_SECRET_KEY", value: "s" },
        ],
      },
    ])
    expect(
      backupsSummary(t, pg, { ...kept, accessKey: "new", secretKey: "s" }, true).lines,
    ).toContain("db.backup.saidNewKeys(db-backups-s3)")
  })

  test("an edit sends only the spec it changes, so an operator's metadata stays", () => {
    const operated = {
      ...pg,
      object: {
        metadata: {
          name: "db",
          namespace: "shop",
          finalizers: ["cnpg.io/cluster"],
          annotations: { "cnpg.io/operatorVersion": "1.27" },
        },
        spec: { plugins: [] },
      },
    } satisfies Database
    const changes = writeBackups(
      operated,
      { ...kept, time: { ...DEFAULT_TIME, weekly: true } },
      true,
    )
    const db = changes.find((c) => c.op === "edit" && c.name === "db")
    expect(db).toMatchObject({ specOnly: true })
    expect(db?.op === "edit" && JSON.parse(db.yaml).metadata).toEqual({ name: "db" })
    for (const change of changes) if (change.op === "edit") expect(change.specOnly).toBe(true)
    for (const change of turnOffBackups(pg))
      if (change.op === "edit") expect(change.specOnly).toBe(true)
  })

  test("PostgreSQL: a new setup without a region gets us-east-1", () => {
    const changes = writeBackups(postgres, { ...target, region: "" })
    expect(created(changes[0])).toMatchObject({ stringData: { REGION: "us-east-1" } })
    expect(at(created(changes[1]), "spec", "configuration", "s3Credentials")).toMatchObject({
      region: { name: "pg-backups-s3", key: "REGION" },
    })
  })

  test("PostgreSQL: a v0.1.1 setup without a region keeps the ObjectStore off REGION", () => {
    const changes = writeBackups(pg, { ...kept, keepDays: 30 }, true, false)
    const store = edits(changes)["db-backups"].spec
    expect(store).toEqual({ retentionPolicy: "30d" })
    expect(changes.filter((c) => c.op === "data")).toEqual([])
    const typed = writeBackups(pg, { ...kept, region: "eu" }, true, false)
    expect(edits(typed)["db-backups"].spec.configuration.s3Credentials.region).toEqual({
      name: "db-backups-s3",
      key: "REGION",
    })
  })

  test("PostgreSQL: a typed region is set in the Secret that stays", () => {
    const [region] = writeBackups(pg, { ...kept, region: "eu" }, true)
    expect(region).toEqual({
      op: "data",
      kind: "Secret",
      name: "db-backups-s3",
      changes: [{ op: "set", key: "REGION", value: "eu" }],
    })
  })

  test("PostgreSQL: another bucket says where earlier backups stay", () => {
    const moved = { ...kept, bucket: "other" }
    expect(
      edits(writeBackups(pg, moved, true))["db-backups"].spec.configuration.destinationPath,
    ).toBe("s3://other/db")
    expect(backupsNotes(t, pg, moved)).toEqual([
      "db.backup.moved(s3://backups/db (http://s3.test:8333))",
      "db.backup.movedPitr",
    ])
  })

  test("PostgreSQL: turning off disables the plugin and pauses the schedule", () => {
    const changed = edits(turnOffBackups(pg))
    expect(changed.db.spec.plugins).toEqual([
      {
        name: "barman-cloud.cloudnative-pg.io",
        enabled: false,
        isWALArchiver: true,
        parameters: { barmanObjectName: "db-backups" },
      },
    ])
    expect(changed["db-scheduled"].spec.suspend).toBe(true)
    expect(turnOffSummary(t, pg).lines).toEqual([
      "db.backup.saidOff(db, s3://backups/db (http://s3.test:8333))",
      "db.backup.saidOffKept(db-backups-s3)",
      "db.backup.saidOffRestart(db)",
    ])
  })

  test("PostgreSQL: turning on again adds the plugin and resumes the schedule", () => {
    const off = on(
      "postgresql",
      "clusters",
      { plugins: [] },
      {
        store: store("db-backups", { retention: "7d", inUse: false }),
        schedules: [schedule("db-scheduled", "0 0 3 * * *", true)],
      },
    )
    const changes = writeBackups(off, kept, true)
    expect(changes.some((c) => c.op === "create")).toBe(false)
    const changed = edits(changes)
    expect(changed.db.spec.plugins[0].parameters.barmanObjectName).toBe("db-backups")
    expect(changed["db-scheduled"].spec).toEqual({ suspend: null })
  })

  test("PostgreSQL: an edit keeps the plugin's other parameters, such as the archive's server name", () => {
    const named = {
      ...pg,
      object: {
        ...pg.object,
        spec: {
          plugins: [
            {
              name: "barman-cloud.cloudnative-pg.io",
              enabled: true,
              isWALArchiver: true,
              parameters: { barmanObjectName: "db-backups", serverName: "db-v2" },
            },
          ],
        },
      },
    } as Database
    expect(edits(writeBackups(named, { ...kept, keepDays: 30 }, true))).not.toHaveProperty("db")
    const old = {
      ...named,
      object: {
        ...named.object,
        spec: {
          plugins: [
            {
              name: "barman-cloud.cloudnative-pg.io",
              parameters: { barmanObjectName: "elsewhere", serverName: "db-v2" },
            },
          ],
        },
      },
    } as Database
    expect(edits(writeBackups(old, kept, true)).db.spec.plugins).toEqual([
      {
        name: "barman-cloud.cloudnative-pg.io",
        isWALArchiver: true,
        parameters: { barmanObjectName: "db-backups", serverName: "db-v2" },
      },
    ])
  })

  test("PostgreSQL: turning off and on again keeps the archive's server name", () => {
    const entry = {
      name: "barman-cloud.cloudnative-pg.io",
      isWALArchiver: true,
      parameters: { barmanObjectName: "db-backups", serverName: "db-v2" },
    }
    const named = { ...pg, object: { ...pg.object, spec: { plugins: [entry] } } } as Database
    const offSpec = edits(turnOffBackups(named)).db.spec
    expect(offSpec.plugins).toEqual([{ ...entry, enabled: false }])
    const off = {
      ...named,
      object: { ...named.object, spec: offSpec },
      backups: { ...named.backups, store: store("db-backups", { retention: "7d", inUse: false }) },
    } as Database
    expect(edits(writeBackups(off, kept, true)).db.spec.plugins).toEqual([
      { ...entry, enabled: true },
    ])
  })

  test("MongoDB: the form reads and writes the scheduled task only, not an earlier one", () => {
    const backup = {
      enabled: true,
      image: "pbm:1",
      storages: {
        backups: { type: "s3", s3: { bucket: "backups", prefix: "db", region: "us-east-1" } },
      },
      tasks: [
        { name: "mine", storageName: "backups", retention: { type: "count", count: 2 } },
        {
          name: "scheduled",
          schedule: "0 3 * * *",
          storageName: "backups",
          retention: { type: "count", count: 90, deleteFromStorage: true },
        },
      ],
    }
    const mongoOn = on(
      "mongodb",
      "perconaservermongodbs",
      { backup },
      {
        store: store("backups", { retention: "2", region: "us-east-1" }),
        schedules: [schedule("db/scheduled", "0 3 * * *")],
      },
    )
    expect(currentTarget(mongoOn).keepDays).toBe(90)
    const moved = edits(writeBackups(mongoOn, { ...currentTarget(mongoOn), bucket: "other" }, true))
    const after = merged((mongoOn.object as { spec: unknown }).spec, moved.db.spec).backup
    expect((after as typeof backup).tasks).toEqual(backup.tasks)
  })

  test("turning off and on again changes only whether a custom schedule is paused", () => {
    const hourly = {
      ...pg,
      backups: { ...pg.backups, schedules: [schedule("db-scheduled", "0 0 * * * *")] },
    } as Database
    expect(edits(turnOffBackups(hourly))["db-scheduled"].spec).toEqual({ suspend: true })
    const off = {
      ...hourly,
      backups: { ...hourly.backups, schedules: [schedule("db-scheduled", "0 0 * * * *", true)] },
    } as Database
    expect(edits(writeBackups(off, currentTarget(off), true))["db-scheduled"].spec).toEqual({
      suspend: null,
    })
    const maria = on(
      "mariadb",
      "mariadbs",
      {},
      {
        store: store("db-scheduled", { retention: "168h", region: "us-east-1" }),
        schedules: [schedule("db-scheduled", "*/30 * * * *")],
      },
    )
    expect(edits(turnOffBackups(maria))["db-scheduled"].spec).toEqual({
      schedule: { suspend: true },
    })
  })

  test("MongoDB: backups whose scheduled task is gone get the whole task again", () => {
    const backup = {
      enabled: true,
      image: "pbm:1",
      storages: { backups: { type: "s3", s3: { bucket: "backups", prefix: "db" } } },
      tasks: [{ name: "mine" }],
    }
    const mongoOn = on(
      "mongodb",
      "perconaservermongodbs",
      { backup },
      { store: store("backups", { region: "us-east-1" }), schedules: [] },
    )
    const patch = edits(writeBackups(mongoOn, currentTarget(mongoOn), true)).db.spec
    const after = merged((mongoOn.object as { spec: unknown }).spec, patch).backup as {
      tasks: Record<string, unknown>[]
    }
    expect(after.tasks).toEqual([
      { name: "mine" },
      {
        name: "scheduled",
        enabled: true,
        schedule: "0 3 * * *",
        storageName: "backups",
        type: "logical",
        retention: { type: "count", count: 7, deleteFromStorage: true },
      },
    ])
  })

  test("MongoDB: weekly backups kept 365 days open in the form as 365 days", () => {
    const fresh = on("mongodb", "perconaservermongodbs", {}, {})
    const year = { ...kept, time: { ...DEFAULT_TIME, weekly: true }, keepDays: 365 }
    const backup = edits(writeBackups(fresh, year, true)).db.spec.backup
    const count = String(backup.tasks[0].retention.count)
    const mongoOn = on(
      "mongodb",
      "perconaservermongodbs",
      { backup },
      {
        store: store("backups", { retention: count, region: "us-east-1" }),
        schedules: [schedule("db/scheduled", "0 3 * * 0")],
      },
    )
    expect(currentTarget(mongoOn).keepDays).toBe(365)
    expect(targetProblems(currentTarget(mongoOn), true)).toEqual([])
    expect(edits(writeBackups(mongoOn, currentTarget(mongoOn), true))).not.toHaveProperty("db")
  })

  test("the keys Secret exists when it is listed, though its values cannot be read", () => {
    const listed = (...names: string[]) =>
      objectList({
        items: [objectKind({ items: names.map((name) => objectSummary({ id: name, name })) })],
      })
    const unread = backupKeys(pg, undefined, listed("db-backups-s3"))
    expect(unread).toEqual({ keysExist: true, regionSaved: true })
    expect(targetProblems(kept, unread.keysExist)).toEqual([])
    expect(backupKeys(pg, undefined, listed("other"))).toEqual({
      keysExist: false,
      regionSaved: false,
    })
    const noRegion = { ACCESS_KEY_ID: "YQ==", ACCESS_SECRET_KEY: "Yg==" }
    expect(backupKeys(pg, noRegion)).toEqual({ keysExist: true, regionSaved: false })
  })

  test("MongoDB: an edit changes the storage and the task in place, and turning off keeps both", () => {
    const backup = {
      enabled: true,
      image: "pbm:1",
      storages: {
        backups: { type: "s3", s3: { bucket: "backups", prefix: "db", region: "us-east-1" } },
      },
      tasks: [
        {
          name: "scheduled",
          schedule: "0 3 * * 0",
          retention: { type: "count", count: 90, deleteFromStorage: true },
        },
        { name: "mine" },
      ],
    }
    const mongoOn = on(
      "mongodb",
      "perconaservermongodbs",
      { backup },
      {
        store: store("backups", { retention: "7", region: "us-east-1" }),
        schedules: [schedule("db/scheduled", "0 3 * * *")],
      },
    )
    const live = (mongoOn.object as { spec: unknown }).spec
    const edited = merged(
      live,
      edits(writeBackups(mongoOn, { ...kept, bucket: "other" }, true)).db.spec,
    ).backup as typeof backup
    expect(edited.storages.backups.s3).toEqual({ ...backup.storages.backups.s3, bucket: "other" })
    expect(edited.tasks.map((task: { name: string }) => task.name)).toEqual(["scheduled", "mine"])
    expect(merged(live, edits(turnOffBackups(mongoOn)).db.spec).backup).toEqual({
      ...backup,
      enabled: false,
    })
  })

  test("MySQL: an edit changes the BackupPolicy, and turning off only unnames it", () => {
    const mysqlOn = on(
      "mysql",
      "mysqlclusters",
      { backupPolicyName: "db-backups" },
      {
        store: store("db-backups", { destination: "s3://backups/moco/shop/db" }),
        schedules: [schedule("db-backups", "0 3 * * *")],
      },
    )
    const changed = edits(
      writeBackups(mysqlOn, { ...kept, time: { ...DEFAULT_TIME, weekly: true } }, true),
    )
    expect(changed["db-backups"].spec.schedule).toBe("0 3 * * 0")
    expect(changed).not.toHaveProperty("db")
    const off = turnOffBackups(mysqlOn)
    expect(edits(off).db.spec).toEqual({ backupPolicyName: null })
    expect(off.filter((c) => c.op !== "edit")).toEqual([])
    expect(Object.keys(edits(off))).toEqual(["db"])
  })

  test("MySQL: a schedule edit leaves the rest of a BackupPolicy as it is", () => {
    const mysqlOn = on(
      "mysql",
      "mysqlclusters",
      { backupPolicyName: "db-backups" },
      {
        store: store("db-backups", { destination: "s3://backups/moco/shop/db" }),
        schedules: [schedule("db-backups", "0 3 * * *")],
      },
    )
    const live = {
      schedule: "0 3 * * *",
      concurrencyPolicy: "Forbid",
      jobConfig: { memory: "4Gi", cpu: "2", threads: 4, bucketConfig: { bucketName: "backups" } },
    }
    const patch = edits(
      writeBackups(mysqlOn, { ...kept, time: { ...DEFAULT_TIME, weekly: true } }, true),
    )["db-backups"]
    expect(merged(live, patch.spec)).toEqual({ ...live, schedule: "0 3 * * 0" })
  })

  test("MySQL: setting up again reuses the kept BackupPolicy and updates it from the form", () => {
    const mysqlOff = on(
      "mysql",
      "mysqlclusters",
      {},
      {
        store: store("db-backups", { destination: "s3://backups/moco/shop/db", inUse: false }),
        schedules: [schedule("db-backups", "0 3 * * *", true)],
      },
    )
    expect(currentTarget(mysqlOff).time).toEqual(DEFAULT_TIME)
    const changes = writeBackups(
      mysqlOff,
      { ...kept, time: { ...DEFAULT_TIME, weekly: true } },
      true,
    )
    expect(changes.filter((c) => c.op === "create")).toEqual([])
    const changed = edits(changes)
    expect(changed["db-backups"].spec.schedule).toBe("0 3 * * 0")
    expect(changed.db.spec.backupPolicyName).toBe("db-backups")
  })

  test("MariaDB: turning off pauses the scheduled Backup, and an edit resumes it", () => {
    const mariaOn = on(
      "mariadb",
      "mariadbs",
      {},
      {
        store: store("db-scheduled", { retention: "168h", region: "us-east-1" }),
        schedules: [schedule("db-scheduled", "0 3 * * *")],
      },
    )
    expect(edits(turnOffBackups(mariaOn))["db-scheduled"].spec).toEqual({
      schedule: { suspend: true },
    })
    const paused = {
      ...mariaOn,
      backups: {
        ...mariaOn.backups,
        store: { ...mariaOn.backups.store, inUse: false },
        schedules: [schedule("db-scheduled", "0 3 * * *", true)],
      },
    } as Database
    const resumed = edits(writeBackups(paused, { ...kept, keepDays: 3 }, true))["db-scheduled"].spec
    expect(resumed.schedule).toEqual({ suspend: null })
    expect(resumed.maxRetention).toBe("72h")
  })
})

describe("backup fields that do not read", () => {
  test("no backup change is written while the backup fields are unknown", () => {
    const unknown = {
      ...postgres,
      object: { ...postgres.object, spec: { instances: 1, plugins: "oops" } },
      backups: {
        ...postgres.backups,
        errors: [
          {
            code: 422,
            reason: "Invalid",
            message: "invalid",
            details: {
              kind: "Cluster",
              name: "pg",
              causes: [
                { reason: "FieldValueInvalid", field: "spec.plugins", message: "invalid type" },
              ],
            },
          },
        ],
      },
    } as Database
    expect(writeBackups(unknown, newBackupTarget())).toEqual([])
    expect(turnOffBackups(unknown)).toEqual([])
  })

  test("a cluster whose plugins is null still gets the backup plugin", () => {
    const odd = {
      ...postgres,
      object: { ...postgres.object, spec: { instances: 1, plugins: null } },
    } as Database
    const edit = writeBackups(odd, { ...target, path: "/shop/", region: "garage" }).find(
      (c) => c.op === "edit",
    )
    if (edit?.op !== "edit") throw new Error("expected an edit")
    expect(JSON.parse(edit.yaml).spec.plugins[0].name).toBe("barman-cloud.cloudnative-pg.io")
  })

  test("a run that does not read does not stop a change to the backups", () => {
    const odd = {
      ...postgres,
      backups: {
        ...postgres.backups,
        runs: [
          {
            ...postgres.backups.runs[0],
            error: { code: 422, reason: "Invalid", message: "invalid type" },
          },
        ],
      },
    } as Database
    expect(backupFieldsUnknown(odd)).toBe(false)
    expect(writeBackups(odd, newBackupTarget()).length).toBeGreaterThan(0)
  })
})
