import type { Schemas } from "@/api/client"
import type { DatabaseSummary, Engine, NewDatabase } from "@/model/databases"
import { importedKeys } from "@/model/imported-keys"
import type { Service } from "@/model/service"

type Change = Schemas.Change
type EnvEdit = Schemas.EnvEdit
type Env = Schemas.EnvVar

export type Target = Pick<Service, "kind" | "name" | "containers">
/** What a service connects to: a database engine, or S3 object storage. */
export type ConnectEngine = Engine | "s3"
/** A database or object store as far as connecting to it goes; also one not created yet. */
export type Connectable = Pick<DatabaseSummary, "name" | "connection" | "app"> & {
  engine: ConnectEngine
  /** S3 bucket names, for object storage. */
  buckets?: string[]
}

/** The variable a service reads the database from, as Railway names it. */
const MAIN: Record<ConnectEngine, string> = {
  postgresql: "DATABASE_URL",
  mongodb: "MONGO_URL",
  mysql: "DATABASE_URL",
  mariadb: "DATABASE_URL",
  dragonfly: "REDIS_URL",
  s3: "S3_ENDPOINT",
}

/** The variable the password goes in, where the URL is a literal that reads it. */
const PASSWORD: Record<ConnectEngine, string | undefined> = {
  postgresql: undefined,
  mongodb: "MONGOPASSWORD",
  mysql: "MYSQLPASSWORD",
  mariadb: "MYSQLPASSWORD",
  dragonfly: "REDIS_PASSWORD",
  s3: "S3_SECRET_ACCESS_KEY",
}

/** The other variables of an S3 connection, after its stem. */
const S3_EXTRAS = ["S3_ACCESS_KEY_ID", "S3_REGION", "S3_BUCKET"] as const

type HasEngine = Pick<Connectable, "engine">

const mainVariable = (database: HasEngine) => MAIN[database.engine]

const PG_EXTRAS = [
  ["PGHOST", "host"],
  ["PGPORT", "port"],
  ["PGUSER", "username"],
  ["PGPASSWORD", "password"],
  ["PGDATABASE", "dbname"],
] as const

export const pgExtras = PG_EXTRAS.map(([name]) => name)

/** `<NAME>_` from the database's name. */
const prefixOf = (database: Pick<DatabaseSummary, "name">) =>
  `${database.name.toUpperCase().replace(/[^A-Z0-9]/g, "_")}_`

export function connectionImports(target: Target) {
  const container = target.containers[0]
  const names = new Map<string, Schemas.ValueSource>()
  const unknown: Schemas.ValueSource[] = []
  for (const entry of container?.importedEnv ?? []) {
    const keys = importedKeys(entry)
    if (!keys) unknown.push(entry.source)
    else for (const { name } of keys) names.set(name, entry.source)
  }
  for (const { name } of container?.env ?? []) names.delete(name)
  return { names, unknown }
}

/** The Secret holding the app user's password, which every connection reads. */
const secretOf = (database: Connectable) => database.app?.secretName

/** Whether a service already reads this database. */
export const connected = (target: Target, database: Connectable) =>
  target.containers.some((c) =>
    c.env.some((e) => e.source.kind === "Secret" && e.source.name === secretOf(database)),
  )

export interface Naming {
  /** The main variable; the suggested one when absent. */
  name?: string
  extras?: boolean
  /** The S3 bucket `S3_BUCKET` names. */
  bucket?: string
}

/** What goes before the companions' standard names: `ORDERS_` for `ORDERS_DATABASE_URL`,
 * nothing for `DATABASE_URL`. */
function stemOf(database: HasEngine, name: string) {
  const stem = name.replace(new RegExp(`_?(${mainVariable(database)}|URL|URI|ENDPOINT)$`), "")
  return stem ? `${stem}_` : ""
}

/** Every variable a connection under `name` sets: the main one, the password, PG* or S3_*. */
export function namesOf(database: HasEngine, name: string, extras = false) {
  const stem = stemOf(database, name)
  const password = PASSWORD[database.engine]
  const more =
    database.engine === "s3"
      ? S3_EXTRAS
      : database.engine === "postgresql" && extras
        ? pgExtras
        : []
  return {
    main: name,
    password: password ? `${stem}${password}` : undefined,
    extras: more.map((e) => `${stem}${e}`),
  }
}

const allNames = (names: ReturnType<typeof namesOf>) => [
  ...(names.password ? [names.password] : []),
  names.main,
  ...names.extras,
]

/** The first of the database's variable names, then the same under its prefix, that none of
 * the services has yet. */
export function suggestedName(
  database: Pick<Connectable, "engine" | "name">,
  targets: Target[],
  extras = false,
): string {
  const main = mainVariable(database)
  const prefix = prefixOf(database)
  const taken = new Set(
    targets.flatMap((target) => [
      ...(target.containers[0]?.env ?? []).map((e) => e.name),
      ...connectionImports(target).names.keys(),
    ]),
  )
  let name = main
  for (let n = 1; allNames(namesOf(database, name, extras)).some((key) => taken.has(key)); n++) {
    name = n === 1 ? `${prefix}${main}` : `${prefix}${n}_${main}`
  }
  return name
}

export type NameProblem = { kind: "invalid" } | { kind: "taken"; name: string; service: string }

/** Why the connection cannot use `name` in these services. */
export function nameProblem(
  database: HasEngine,
  targets: Target[],
  name: string,
  extras = false,
): NameProblem | undefined {
  if (variableProblem(name)) return { kind: "invalid" }
  const names = allNames(namesOf(database, name, extras))
  for (const target of targets) {
    const taken = names.find((n) => target.containers[0]?.env.some((e) => e.name === n))
    if (taken) return { kind: "taken", name: taken, service: target.name }
  }
  return undefined
}

/** The URL a service reads, with `$(password)` where the password goes. */
function urlOf(database: Connectable, app: NonNullable<Connectable["app"]>, password: string) {
  const { host, port, options } = database.connection
  switch (database.engine) {
    case "mongodb": {
      const query = [options, `authSource=${app.database}`].filter(Boolean).join("&")
      return `mongodb://${app.username}:$(${password})@${host}:${port}/${app.database}?${query}`
    }
    case "dragonfly":
      return `redis://:$(${password})@${host}:${port}`
    case "postgresql":
      return `postgresql://${app.username}:$(${password})@${host}:${port}/${app.database ?? ""}`
    case "mysql":
    case "mariadb":
      return `mysql://${app.username}:$(${password})@${host}:${port}/${app.database ?? ""}`
    case "s3":
      return `http://${host}:${port}`
  }
}

/** The variables one service gets: PostgreSQL's from its Secret; for the others, the password
 * before the URL that reads it. */
export function variablesFor(
  database: Connectable,
  target: Target,
  { name, extras = false, bucket }: Naming = {},
): EnvEdit[] {
  const app = database.app
  if (!app) return []
  const names = namesOf(database, name ?? suggestedName(database, [target], extras), extras)
  const secret = (variable: string, key: string): EnvEdit => ({
    op: "set",
    name: variable,
    valueFrom: { secretKeyRef: { name: app.secretName, key } },
  })
  if (database.engine === "postgresql")
    return [
      secret(names.main, "uri"),
      ...(extras ? PG_EXTRAS.map(([, key], i) => secret(names.extras[i] ?? "", key)) : []),
    ]
  const password = names.password ?? PASSWORD[database.engine] ?? "PASSWORD"
  if (database.engine === "s3") {
    const [accessKey = "", region = "", bucketName = ""] = names.extras
    return [
      { op: "set", name: names.main, value: urlOf(database, app, password) },
      secret(accessKey, database.connection.usernameKey ?? "accessKey"),
      secret(password, app.passwordKey),
      { op: "set", name: region, value: "us-east-1" },
      ...(bucket ? [{ op: "set" as const, name: bucketName, value: bucket }] : []),
    ]
  }
  return [
    secret(password, app.passwordKey),
    { op: "set", name: names.main, value: urlOf(database, app, password) },
  ]
}

/** The plan's changes: the variables, for each service. */
export function connectChanges(
  database: Connectable,
  targets: Target[],
  naming: Naming = {},
): Change[] {
  const name = naming.name ?? suggestedName(database, targets, naming.extras)
  return targets.map((target) => ({
    op: "env",
    workload: { kind: target.kind, name: target.name },
    ...(target.containers.length > 1 ? { container: target.containers[0]?.name } : {}),
    changes: variablesFor(database, target, { ...naming, name }),
  }))
}

/** Workloads whose variables can be set; the database's own and other tools' are left out. */
export const candidates = (services: Service[]): Service[] =>
  services.filter((s) => !s.dataStore && !s.provenance.tool)

/** The variables a plain value reads. `$$` is a `$` as text, so `$$(NAME)` reads nothing. */
const referencesIn = (value: string) =>
  [...value.matchAll(/\$\$|\$\(([A-Za-z_][A-Za-z0-9_]*)\)/g)].flatMap((m) => m[1] ?? [])

const references = (env: Env) =>
  env.source.kind === "Literal" ? referencesIn(env.value ?? "") : []

/** A set keeps its place or goes last. Only earlier variables can be read. */
function readAfter(env: Env[], edits: EnvEdit[], going: Set<string>) {
  const values = new Map(env.map((e) => [e.name, references(e)]))
  for (const edit of edits) {
    if (edit.op === "remove") values.delete(edit.name)
    else values.set(edit.name, "value" in edit ? referencesIn(edit.value) : [])
  }
  const seen = new Set<string>()
  const read = new Set<string>()
  for (const [name, refs] of values) {
    if (going.has(name)) continue
    for (const ref of refs) if (seen.has(ref)) read.add(ref)
    seen.add(name)
  }
  return read
}

/** The database a Secret-backed variable reads: its app user's Secret, or the one its connection
 * names. */
const bySecret = (env: Env, databases: DatabaseSummary[]) =>
  env.source.kind === "Secret"
    ? databases.find(
        (d) => d.app?.secretName === env.source.name || d.connection.secretName === env.source.name,
      )
    : undefined

/** The database a variable of a container reads: from its Secret, or, for `MONGO_URL`, through
 * a `$(VAR)` that does. */
export function databaseOfEnv(
  env: Env,
  siblings: Env[],
  databases: DatabaseSummary[],
): DatabaseSummary | undefined {
  const direct = bySecret(env, databases)
  if (direct || env.source.kind !== "Literal") return direct
  for (const name of references(env)) {
    const sibling = siblings.find((e) => e.name === name)
    const found = sibling ? bySecret(sibling, databases) : undefined
    if (found) return found
  }
  return undefined
}

/** What disconnecting `variable` removes from a container: it, and for MongoDB the URL and
 * password that need each other. A password another URL still reads stays. */
export function disconnection(
  variable: string,
  env: Env[],
  databases: DatabaseSummary[],
  edits: EnvEdit[] = [],
): { database: DatabaseSummary; names: string[] } | undefined {
  const own = env.find((e) => e.name === variable)
  const database = own ? databaseOfEnv(own, env, databases) : undefined
  if (!own || !database) return undefined
  const urls = urlsWith(own, env).filter((e) => databaseOfEnv(e, env, databases) === database)
  const going = new Set([variable, ...urls.map((e) => e.name)])
  const read = readAfter(env, edits, going)
  for (const name of urls.flatMap(references)) {
    const sibling = env.find((e) => e.name === name)
    if (sibling && !read.has(name) && bySecret(sibling, databases) === database) going.add(name)
  }
  return { database, names: env.map((e) => e.name).filter((n) => going.has(n)) }
}

/** The URL `own` is, or the URLs that read it as their password. */
function urlsWith(own: Env, env: Env[]): Env[] {
  if (own.source.kind === "Literal") return [own]
  if (own.source.kind !== "Secret") return []
  return env.filter((e) => references(e).includes(own.name))
}

/** The plan's change for disconnecting: the variables removed, the database left as it is. */
export function disconnectChange(target: Target, container: string, names: string[]): Change {
  return {
    op: "env",
    workload: { kind: target.kind, name: target.name },
    ...(target.containers.length > 1 ? { container } : {}),
    changes: names.map((name) => ({ op: "remove", name })),
  }
}

/** What a service reads of one database or store, by the container that has the variables. */
export interface Reader {
  service: Service
  parts: { container: string; names: string[] }[]
}

/** The Secrets that hold a password or key of a database or store. */
const secretsOf = ({ app, connection }: Connectable) =>
  new Set([app?.secretName, connection.secretName].filter(Boolean))

/** Whether a value names the database's own Service, by any of its cluster names. */
function pointsAt({ connection }: Connectable) {
  const [service = "", namespace = ""] = connection.host.split(".")
  const escaped = [service, namespace].map((s) => s.replace(/[^\w-]/g, "\\$&"))
  const host = new RegExp(
    `(^|//|[@,])${escaped[0]}(\\.${escaped[1]}(\\.svc(\\.[\\w.-]+)?)?)?:${connection.port}(?!\\d)`,
  )
  return (value: string | null | undefined) => service !== "" && host.test(value ?? "")
}

/** The variables of a container that read the database or store: its Secret, an address of it, a
 * value with either in it, and the region and bucket that go with an S3 key. A database restored
 * from another shares its Secret, so what the address of one of `others` needs is left out. */
function readsOf(env: Env[], database: Connectable, others: Connectable[]): string[] {
  const secrets = secretsOf(database)
  const here = pointsAt(database)
  const there = others.map(pointsAt)
  const elsewhere = env.filter((e) => !here(e.value) && there.some((at) => at(e.value)))
  const kept = new Set(elsewhere.flatMap((e) => [e.name, ...references(e)]))
  const direct = new Set(
    env
      .filter((e) =>
        e.source.kind === "Secret"
          ? secrets.has(e.source.name ?? "") && !kept.has(e.name)
          : here(e.value),
      )
      .map((e) => e.name),
  )
  const beside = new Set(
    database.engine === "s3"
      ? [...direct].flatMap((name) => {
          const stem = /^(.*)S3_(ENDPOINT|ACCESS_KEY_ID|SECRET_ACCESS_KEY)$/.exec(name)?.[1]
          return stem === undefined ? [] : [`${stem}S3_REGION`, `${stem}S3_BUCKET`]
        })
      : [],
  )
  return env
    .filter(
      (e) => direct.has(e.name) || beside.has(e.name) || references(e).some((r) => direct.has(r)),
    )
    .map((e) => e.name)
}

/** The services that read a database or store, not one of `others`. Its own workloads are left
 * out. */
export const readersOf = (
  services: Service[],
  database: Connectable,
  others: Connectable[] = [],
): Reader[] =>
  services
    .filter((s) => !s.dataStore)
    .map((service) => ({
      service,
      parts: service.containers
        .map((c) => ({ container: c.name, names: readsOf(c.env, database, others) }))
        .filter(({ names }) => names.length > 0),
    }))
    .filter(({ parts }) => parts.length > 0)

/** The plan's changes for disconnecting a reader: its variables removed, the database left. */
export const disconnectReader = ({ service, parts }: Reader): Change[] =>
  parts.map(({ container, names }) => disconnectChange(service, container, names))

/** What a database the drawer is about to create will be, for connecting services to it. */
export function pendingDatabase(form: NewDatabase, project: string): Connectable {
  const { engine, name } = form
  const at = (host: string) => `${host}.${project}.svc`
  switch (engine) {
    case "postgresql":
      return {
        engine,
        name,
        connection: {
          host: at(`${name}-rw`),
          port: 5432,
          secretName: `${name}-app`,
          passwordKey: "password",
        },
        app: {
          username: "app",
          database: "app",
          secretName: `${name}-app`,
          passwordKey: "password",
        },
      }
    case "mongodb":
      return {
        engine,
        name,
        connection: {
          host: at(`${name}-rs0`),
          port: 27017,
          secretName: `${name}-secrets`,
          passwordKey: "MONGODB_DATABASE_ADMIN_PASSWORD",
          options: "replicaSet=rs0",
        },
        app: {
          username: "app",
          database: "app",
          secretName: `${name}-custom-user-secret`,
          passwordKey: "app",
        },
      }
    case "mysql": {
      const user = { secretName: `${name}-app`, passwordKey: "password" }
      return {
        engine,
        name,
        connection: {
          host: at(`moco-${name}-primary`),
          port: 3306,
          username: "app",
          database: "app",
          ...user,
        },
        app: { username: "app", database: "app", ...user },
      }
    }
    case "mariadb": {
      const user = { secretName: `${name}-app`, passwordKey: "password" }
      return {
        engine,
        name,
        connection: {
          host: at(form.members > 1 ? `${name}-primary` : name),
          port: 3306,
          username: "app",
          database: "app",
          ...user,
        },
        app: { username: "app", database: "app", ...user },
      }
    }
    case "dragonfly": {
      const user = { secretName: `${name}-auth`, passwordKey: "password" }
      return {
        engine,
        name,
        connection: { host: at(name), port: 6379, ...user },
        app: { username: "default", ...user },
      }
    }
  }
}

const variableProblem = (name: string) => !/^[A-Za-z_][A-Za-z0-9_]*$/.test(name)
