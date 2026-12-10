import { afterAll, beforeAll, describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { actionOf, describe as describePlan } from "@/components/plan/describe"
import { databaseLink } from "@/lib/place"
import { databaseNodes } from "@/model/database-parts"
import { engineTemplates, postgresTemplate } from "@/test/fixtures"

import {
  backUpNowSummary,
  backupKeys,
  backupsForm,
  backupFieldsUnknown,
  backupsSummary,
  isStalled,
  commands,
  connectionUri,
  createDatabase,
  databaseAddress,
  DATABASE_LABEL,
  deleteDatabase,
  eventsOf,
  nameProblem,
  newBackupTarget,
  newDatabase,
  passwordSecret,
  outside,
  dragonflyArgs,
  dragonflyLeastMemory,
  amountsOf,
  shapeForm,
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

  test("a MongoDB 8 that Zeabur did not create gets no note", () => {
    expect(rseqNote(community)).toBeUndefined()
  })
})

describe("backups", () => {
  test("a target needs an endpoint, a bucket, both keys and a sensible retention", () => {
    expect(targetProblems(newBackupTarget())).toEqual(["endpoint", "bucket", "keys"])
    expect(targetProblems(target)).toEqual([])
    expect(targetProblems({ ...target, keepDays: 0 })).toEqual(["keep"])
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

  test("the form sends the members, the resources and the storage", () => {
    const resources = { requests: { cpu: "500m" }, limits: { memory: "1Gi" } }
    expect(shapeForm({ members: 3, resources, storage: " 20Gi " })).toEqual({
      members: 3,
      resources,
      storage: "20Gi",
    })
    expect(shapeForm({ members: 1, storage: "10Gi" }).resources).toBeUndefined()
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

  test("Dragonfly's memory limit must hold 320 MiB for each thread, and it runs at least one", () => {
    expect(dragonflyLeastMemory({ cpu: "4" })).toBe("1280Mi")
    expect(dragonflyLeastMemory({ cpu: "1500m" })).toBe("640Mi")
    expect(dragonflyLeastMemory({ memory: "1Gi" })).toBe("320Mi")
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
      changes: [
        {
          op: "edit" as const,
          resource: { group: "postgresql.cnpg.io", version: "v1", resource: "clusters" },
          name: "pg",
          yaml: "{}",
        },
      ],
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
})

describe("changing backups", () => {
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

  test("the form goes to the server as typed; empty keys keep the Secret's", () => {
    expect(backupsForm({ ...target, path: " /nightly/ " }, true)).toMatchObject({
      endpoint: "http://s3.test:8333",
      bucket: "backups",
      path: "/nightly/",
      keys: { type: "typed", accessKey: "id", secretKey: "secret" },
      keepDays: target.keepDays,
    })
    expect(backupsForm(kept, true).keys).toBeUndefined()
    expect(backupsForm({ ...kept, destination: "r2" }, true).keys).toEqual({
      type: "destination",
      name: "r2",
    })
  })
})

describe("backup fields that do not read", () => {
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
  })
})
