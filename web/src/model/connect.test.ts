import { describe, expect, test } from "bun:test"

import {
  candidates,
  connectChanges,
  connected,
  connectionImports,
  databaseOfEnv,
  disconnectChange,
  disconnectReader,
  disconnection,
  nameProblem,
  namesOf,
  pendingDatabase,
  readersOf,
  suggestedName,
  variablesFor,
  type Target,
} from "@/model/connect"
import { newDatabase, type Database } from "@/model/databases"
import { newObjectStorage, pendingObjectStorage } from "@/model/object-storage"
import type { Service } from "@/model/service"

const postgres = {
  engine: "postgresql",
  name: "pg-main",
  connection: {
    host: "pg-main-rw.shop.svc",
    port: 5432,
    secretName: "pg-main-app",
    passwordKey: "password",
  },
  app: { username: "app", database: "app", secretName: "pg-main-app", passwordKey: "password" },
} as Database

const mongo = {
  engine: "mongodb",
  name: "mongo",
  connection: {
    host: "mongo-rs0.shop.svc",
    port: 27017,
    secretName: "mongo-secrets",
    passwordKey: "MONGODB_DATABASE_ADMIN_PASSWORD",
    options: "replicaSet=rs0",
  },
  app: {
    username: "app",
    database: "app",
    secretName: "mongo-custom-user-secret",
    passwordKey: "app",
  },
} as Database

type Env = Service["containers"][number]["env"][number]
const literal = (name: string, value: string) =>
  ({ name, value, source: { kind: "Literal" } }) as Env
const fromSecret = (name: string, secret: string, key: string) =>
  ({ name, source: { kind: "Secret", name: secret, key } }) as Env

type Import = Target["containers"][number]["importedEnv"][number]

const web = (
  env: Env[] = [],
  containers = 1,
  imports: Pick<Import, "source" | "prefix" | "keys">[] = [],
): Target => ({
  kind: "Deployment",
  name: "web",
  containers: Array.from({ length: containers }, (_, i) => ({
    name: i === 0 ? "web" : `side-${i}`,
    env: i === 0 ? env : [],
    importedEnv: i === 0 ? imports : [],
  })) as Target["containers"],
})

describe("connecting a database to a service", () => {
  test("imported names are allowed but never suggested", () => {
    const target = web([], 1, [
      { source: { kind: "Secret", name: "defaults" }, keys: ["DATABASE_URL"] },
      { source: { kind: "ConfigMap", name: "app" }, prefix: "PG_MAIN_", keys: ["PGHOST"] },
    ])
    expect(suggestedName(postgres, [target], true)).toBe("PG_MAIN_2_DATABASE_URL")
    expect(nameProblem(postgres, [target], "DATABASE_URL")).toBeUndefined()
  })

  test("the last import wins and unread names stay unknown", () => {
    const source = { kind: "ConfigMap", name: "app" } as const
    const hidden = { kind: "Secret", name: "hidden" } as const
    const target = web([], 1, [
      { source: { kind: "Secret", name: "defaults" }, keys: ["DATABASE_URL"] },
      { source, prefix: "DATABASE_", keys: ["URL"] },
      { source: hidden },
    ])
    const imports = connectionImports(target)
    expect(imports.names.get("DATABASE_URL")).toEqual(source)
    expect(imports.unknown).toEqual([hidden])
    const explicit = web([literal("DATABASE_URL", "local")], 1, [
      { source, keys: ["DATABASE_URL"] },
    ])
    expect(connectionImports(explicit).names.has("DATABASE_URL")).toBe(false)
    expect(nameProblem(postgres, [explicit], "DATABASE_URL")?.kind).toBe("taken")
  })

  test("PostgreSQL gives DATABASE_URL from the uri key, and PG* on request", () => {
    expect(variablesFor(postgres, web())).toEqual([
      {
        op: "set",
        name: "DATABASE_URL",
        valueFrom: { secretKeyRef: { name: "pg-main-app", key: "uri" } },
      },
    ])
    const names = variablesFor(postgres, web(), { extras: true }).map((e) => e.name)
    expect(names).toEqual([
      "DATABASE_URL",
      "PGHOST",
      "PGPORT",
      "PGUSER",
      "PGPASSWORD",
      "PGDATABASE",
    ])
  })

  test("MongoDB reads the password first, then builds MONGO_URL from it", () => {
    expect(variablesFor(mongo, web())).toEqual([
      {
        op: "set",
        name: "MONGOPASSWORD",
        valueFrom: { secretKeyRef: { name: "mongo-custom-user-secret", key: "app" } },
      },
      {
        op: "set",
        name: "MONGO_URL",
        value:
          "mongodb://app:$(MONGOPASSWORD)@mongo-rs0.shop.svc:27017/app?replicaSet=rs0&authSource=app",
      },
    ])
  })

  test("a name the service has gets the database's prefix", () => {
    const names = variablesFor(postgres, web([literal("DATABASE_URL", "x")]), { extras: true }).map(
      (e) => e.name,
    )
    expect(names[0]).toBe("PG_MAIN_DATABASE_URL")
    expect(names[1]).toBe("PG_MAIN_PGHOST")
    expect(variablesFor(mongo, web([literal("MONGO_URL", "x")]))[1]).toHaveProperty(
      "value",
      expect.stringContaining("$(MONGO_MONGOPASSWORD)"),
    )
  })

  test("a chosen name; the companions follow it", () => {
    expect(
      variablesFor(postgres, web(), { name: "ORDERS_URL", extras: true }).map((e) => e.name),
    ).toEqual([
      "ORDERS_URL",
      "ORDERS_PGHOST",
      "ORDERS_PGPORT",
      "ORDERS_PGUSER",
      "ORDERS_PGPASSWORD",
      "ORDERS_PGDATABASE",
    ])
    const [password, url] = variablesFor(mongo, web(), { name: "SESSIONS_URL" })
    expect(password?.name).toBe("SESSIONS_MONGOPASSWORD")
    expect(url?.name).toBe("SESSIONS_URL")
    expect(url).toHaveProperty("value", expect.stringContaining("$(SESSIONS_MONGOPASSWORD)@"))
    expect(namesOf(mongo, "MONGO_URL").password).toBe("MONGOPASSWORD")
    expect(namesOf(mongo, "DB").password).toBe("DB_MONGOPASSWORD")
  })

  test("the suggestion is free in every service, MongoDB's password too", () => {
    expect(suggestedName(postgres, [web()])).toBe("DATABASE_URL")
    const other = { ...web([literal("DATABASE_URL", "x")]), name: "api" }
    expect(suggestedName(postgres, [web(), other])).toBe("PG_MAIN_DATABASE_URL")
    expect(suggestedName(mongo, [web([literal("MONGOPASSWORD", "x")])])).toBe("MONGO_MONGO_URL")
    const both = web([literal("DATABASE_URL", "x"), literal("PG_MAIN_DATABASE_URL", "y")])
    expect(suggestedName(postgres, [both])).toBe("PG_MAIN_2_DATABASE_URL")
    expect(suggestedName(postgres, [web([literal("PGHOST", "x")])], true)).toBe(
      "PG_MAIN_DATABASE_URL",
    )
  })

  test("a name must be a variable name and free in each service", () => {
    expect(nameProblem(postgres, [web()], "DATABASE_URL")).toBeUndefined()
    expect(nameProblem(postgres, [web()], "1URL")).toEqual({ kind: "invalid" })
    expect(nameProblem(postgres, [web()], "DATABASE-URL")).toEqual({ kind: "invalid" })
    expect(nameProblem(postgres, [web([literal("DATABASE_URL", "x")])], "DATABASE_URL")).toEqual({
      kind: "taken",
      name: "DATABASE_URL",
      service: "web",
    })
    expect(nameProblem(mongo, [web([literal("MONGOPASSWORD", "x")])], "MONGO_URL")).toEqual({
      kind: "taken",
      name: "MONGOPASSWORD",
      service: "web",
    })
    expect(nameProblem(postgres, [web([literal("PGHOST", "x")])], "DATABASE_URL", true)).toEqual({
      kind: "taken",
      name: "PGHOST",
      service: "web",
    })
  })

  test("several services get the same name", () => {
    const other = { ...web([literal("DATABASE_URL", "x")]), name: "api" }
    const changes = connectChanges(postgres, [web(), other])
    expect(changes.map((c) => (c.op === "env" ? c.changes[0]?.name : ""))).toEqual([
      "PG_MAIN_DATABASE_URL",
      "PG_MAIN_DATABASE_URL",
    ])
  })

  test("disconnecting PostgreSQL removes the one variable", () => {
    const env = [
      fromSecret("DATABASE_URL", "pg-main-app", "uri"),
      fromSecret("PGHOST", "pg-main-app", "host"),
      literal("PORT", "3000"),
    ]
    expect(disconnection("DATABASE_URL", env, [postgres, mongo])).toEqual({
      database: postgres,
      names: ["DATABASE_URL"],
    })
    expect(disconnection("PORT", env, [postgres, mongo])).toBeUndefined()
    expect(disconnection("MISSING", env, [postgres])).toBeUndefined()
  })

  test("disconnecting keeps a variable that holds the name as text, `$$(NAME)`", () => {
    const env = [
      fromSecret("DATABASE_URL", "pg-main-app", "uri"),
      literal("HINT", "set $$(DATABASE_URL) first"),
      literal("COPY", "$$$(DATABASE_URL)"),
    ]
    expect(disconnection("DATABASE_URL", env, [postgres])?.names).toEqual(["DATABASE_URL", "COPY"])
  })

  test("disconnecting MongoDB removes the URL and its password, from either row", () => {
    const env = [
      fromSecret("MONGOPASSWORD", "mongo-custom-user-secret", "app"),
      literal("MONGO_URL", "mongodb://app:$(MONGOPASSWORD)@mongo-rs0.shop.svc:27017/app"),
      literal("PORT", "3000"),
    ]
    const both = { database: mongo, names: ["MONGOPASSWORD", "MONGO_URL"] }
    expect(disconnection("MONGO_URL", env, [postgres, mongo])).toEqual(both)
    expect(disconnection("MONGOPASSWORD", env, [postgres, mongo])).toEqual(both)
  })

  test("a renamed URL keeps its password", () => {
    const env = [
      fromSecret("MONGOPASSWORD", "mongo-custom-user-secret", "app"),
      literal("MONGO_URL", "$(MONGOPASSWORD)"),
    ]
    expect(
      disconnection(
        "MONGO_URL",
        env,
        [mongo],
        [
          { op: "remove", name: "MONGO_URL" },
          { op: "set", name: "DB_URL", value: "$(MONGOPASSWORD)" },
        ],
      )?.names,
    ).toEqual(["MONGO_URL"])
  })

  test("only later readers in the edited list keep the password", () => {
    const env = [
      literal("EARLY", "$(MONGOPASSWORD)"),
      fromSecret("MONGOPASSWORD", "mongo-custom-user-secret", "app"),
      literal("MONGO_URL", "$(MONGOPASSWORD)"),
      literal("COPY", "$(MONGOPASSWORD)"),
    ]
    expect(
      disconnection(
        "MONGO_URL",
        env,
        [mongo],
        [
          { op: "remove", name: "MONGO_URL" },
          { op: "set", name: "COPY", value: "$$(MONGOPASSWORD)" },
        ],
      )?.names,
    ).toEqual(["MONGOPASSWORD", "MONGO_URL"])
  })

  test("a password another URL still reads stays", () => {
    const env = [
      fromSecret("MONGOPASSWORD", "mongo-custom-user-secret", "app"),
      literal("MONGO_URL", "mongodb://app:$(MONGOPASSWORD)@mongo-rs0/app"),
      literal("REPLICA_URL", "mongodb://app:$(MONGOPASSWORD)@mongo-rs0-1/app"),
    ]
    expect(disconnection("MONGO_URL", env, [mongo])?.names).toEqual(["MONGO_URL"])
  })

  test("a variable read from the database's own Secret counts, as made before naming", () => {
    const admin = fromSecret("ADMIN_PASSWORD", "mongo-secrets", "MONGODB_DATABASE_ADMIN_PASSWORD")
    expect(databaseOfEnv(admin, [admin], [postgres, mongo])?.name).toBe("mongo")
    const old = [
      fromSecret("MONGO_MONGOPASSWORD", "mongo-custom-user-secret", "app"),
      literal("MONGO_MONGO_URL", "mongodb://app:$(MONGO_MONGOPASSWORD)@mongo-rs0/app"),
    ]
    expect(disconnection("MONGO_MONGO_URL", old, [mongo])?.names).toEqual([
      "MONGO_MONGOPASSWORD",
      "MONGO_MONGO_URL",
    ])
  })

  test("the removal patch names the container only when there are several", () => {
    expect(disconnectChange(web(), "web", ["DATABASE_URL"])).toEqual({
      op: "env",
      workload: { kind: "Deployment", name: "web" },
      changes: [{ op: "remove", name: "DATABASE_URL" }],
    })
    expect(disconnectChange(web([], 2), "side-1", ["X"])).toMatchObject({ container: "side-1" })
  })

  test("a database without an app user gives nothing", () => {
    expect(variablesFor({ ...mongo, app: undefined }, web())).toEqual([])
  })

  test("several containers name the first", () => {
    const [change] = connectChanges(postgres, [web([], 2)])
    expect(change).toMatchObject({ op: "env", container: "web" })
    expect(connectChanges(postgres, [web()])[0]).not.toHaveProperty("container")
  })

  test("a variable says which database it reads, also through $(VAR)", () => {
    const password = fromSecret("MONGOPASSWORD", "mongo-custom-user-secret", "app")
    const url = literal("MONGO_URL", "mongodb://app:$(MONGOPASSWORD)@mongo-rs0.shop.svc:27017/app")
    const env = [password, url, literal("PORT", "3000")]
    expect(databaseOfEnv(url, env, [postgres, mongo])?.name).toBe("mongo")
    expect(databaseOfEnv(password, env, [postgres, mongo])?.name).toBe("mongo")
    expect(databaseOfEnv(env[2] as Env, env, [postgres, mongo])).toBeUndefined()
    expect(connected(web(env), mongo)).toBe(true)
    expect(connected(web(env), postgres)).toBe(false)
  })

  test("only services, not the database's own or another tool's", () => {
    const service = (name: string, extra: Partial<Service> = {}) =>
      ({ kind: "Deployment", name, provenance: {}, ...extra }) as Service
    const all = [
      service("web"),
      service("api"),
      service("mongo-rs0", { kind: "StatefulSet", dataStore: {} as Service["dataStore"] }),
      service("chart", {
        provenance: { tool: "Helm" } as Service["provenance"],
      }),
    ]
    expect(candidates(all).map((s) => s.name)).toEqual(["web", "api"])
  })

  test("a database created in the same plan is connected by the names its operator gives", () => {
    const pg = pendingDatabase({ ...newDatabase("postgresql", 1), name: "pg-main" }, "shop")
    expect(variablesFor(pg, web())).toEqual(variablesFor(postgres, web()))
    const mg = pendingDatabase({ ...newDatabase("mongodb", 1), name: "mongo" }, "shop")
    expect(variablesFor(mg, web())).toEqual(variablesFor(mongo, web()))
  })
})

describe("which services use a database or store", () => {
  const service = (env: Env[], more: Partial<Service> = {}) =>
    ({ ...web(env), id: "Deployment/web", ...more }) as Service
  const namesIn = (env: Env[], database: Parameters<typeof readersOf>[1] = postgres) =>
    readersOf([service(env)], database).flatMap((r) => r.parts.flatMap((p) => p.names))

  test("every variable that reads its Secret or its address, and nothing else", () => {
    expect(
      namesIn([
        fromSecret("DATABASE_URL", "pg-main-app", "uri"),
        literal("PGHOST_PORT", "pg-main-rw.shop.svc:5432"),
        literal("JDBC", "jdbc:postgresql://pg-main-rw.shop.svc.cluster.local:5432/app"),
        literal("SHORT", "postgres://app@pg-main-rw:5432/app"),
        literal("COPY", "$(DATABASE_URL)?sslmode=disable"),
        literal("OTHER_PORT", "pg-main-rw.shop.svc:54321"),
        literal("OTHER_PROJECT", "pg-main-rw.lab.svc:5432"),
        literal("OTHER_NAME", "old-pg-main-rw.shop.svc:5432"),
        fromSecret("TOKEN", "github", "token"),
      ]),
    ).toEqual(["DATABASE_URL", "PGHOST_PORT", "JDBC", "SHORT", "COPY"])
  })

  test("a service that reads neither does not use it", () => {
    expect(readersOf([service([literal("PORT", "8080")])], postgres)).toEqual([])
  })

  test("the region and bucket beside an S3 key go with it, others stay", () => {
    const store = pendingObjectStorage(newObjectStorage(), "shop")
    expect(
      namesIn(
        [
          literal("S3_ENDPOINT", "http://files-s3.shop.svc:8333"),
          fromSecret("S3_ACCESS_KEY_ID", "files-app", "accessKey"),
          fromSecret("S3_SECRET_ACCESS_KEY", "files-app", "secretKey"),
          literal("S3_REGION", "us-east-1"),
          literal("S3_BUCKET", "uploads"),
          literal("BACKUP_S3_BUCKET", "elsewhere"),
        ],
        store,
      ),
    ).toEqual(["S3_ENDPOINT", "S3_ACCESS_KEY_ID", "S3_SECRET_ACCESS_KEY", "S3_REGION", "S3_BUCKET"])
  })

  test("the password that another database's address shares stays with that one", () => {
    const restored = {
      ...postgres,
      name: "pg-restored",
      connection: { ...postgres.connection, host: "pg-restored-rw.shop.svc" },
    } as Database
    const env = [
      fromSecret("PGPASSWORD", "pg-main-app", "password"),
      literal("DATABASE_URL", "postgresql://app:$(PGPASSWORD)@pg-restored-rw.shop.svc:5432/app"),
    ]
    expect(readersOf([service(env)], postgres, [restored])).toEqual([])
    const [reader] = readersOf([service(env)], restored, [postgres])
    expect(reader?.parts[0]?.names).toEqual(["PGPASSWORD", "DATABASE_URL"])
  })

  test("disconnecting removes those variables and leaves the rest", () => {
    const [reader] = readersOf(
      [service([fromSecret("DATABASE_URL", "pg-main-app", "uri"), literal("PORT", "8080")])],
      postgres,
    )
    expect(reader && JSON.stringify(disconnectReader(reader))).toContain(
      '[{"op":"remove","name":"DATABASE_URL"}]',
    )
  })
})

describe("connecting MySQL, MariaDB and Dragonfly", () => {
  test("each reads its password, then builds its URL from it", () => {
    const mysql = pendingDatabase({ ...newDatabase("mysql", 1), name: "orders" }, "shop")
    expect(variablesFor(mysql, web())).toEqual([
      {
        op: "set",
        name: "MYSQLPASSWORD",
        valueFrom: { secretKeyRef: { name: "orders-app", key: "password" } },
      },
      {
        op: "set",
        name: "DATABASE_URL",
        value: "mysql://app:$(MYSQLPASSWORD)@moco-orders-primary.shop.svc:3306/app",
      },
    ])
    const maria = pendingDatabase({ ...newDatabase("mariadb", 1), members: 2 }, "shop")
    expect(variablesFor(maria, web()).at(-1)).toHaveProperty(
      "value",
      "mysql://app:$(MYSQLPASSWORD)@mariadb-primary.shop.svc:3306/app",
    )
    const cache = pendingDatabase(newDatabase("dragonfly", 1), "shop")
    expect(variablesFor(cache, web(), { name: "CACHE_REDIS_URL" })).toEqual([
      {
        op: "set",
        name: "CACHE_REDIS_PASSWORD",
        valueFrom: { secretKeyRef: { name: "dragonfly-auth", key: "password" } },
      },
      {
        op: "set",
        name: "CACHE_REDIS_URL",
        value: "redis://:$(CACHE_REDIS_PASSWORD)@dragonfly.shop.svc:6379",
      },
    ])
  })
})

describe("connecting object storage", () => {
  const store = pendingObjectStorage({ ...newObjectStorage(), buckets: ["uploads"] }, "shop")
  const app = web()

  test("gives the endpoint, both keys from the Secret, the region and the bucket", () => {
    expect(variablesFor(store, app, { bucket: "uploads" })).toEqual([
      { op: "set", name: "S3_ENDPOINT", value: "http://files-s3.shop.svc:8333" },
      {
        op: "set",
        name: "S3_ACCESS_KEY_ID",
        valueFrom: { secretKeyRef: { name: "files-app", key: "accessKey" } },
      },
      {
        op: "set",
        name: "S3_SECRET_ACCESS_KEY",
        valueFrom: { secretKeyRef: { name: "files-app", key: "secretKey" } },
      },
      { op: "set", name: "S3_REGION", value: "us-east-1" },
      { op: "set", name: "S3_BUCKET", value: "uploads" },
    ])
  })

  test("a taken endpoint name gets the store's prefix, the keys too", () => {
    const taken = web([literal("S3_BUCKET", "x")])
    const name = suggestedName(store, [taken])
    expect(name).toBe("FILES_S3_ENDPOINT")
    expect(namesOf(store, name).extras).toEqual([
      "FILES_S3_ACCESS_KEY_ID",
      "FILES_S3_REGION",
      "FILES_S3_BUCKET",
    ])
  })
})
