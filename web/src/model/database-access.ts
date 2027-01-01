import { getExportDatabaseUrl } from "@/api/zeabur"
import { type Database, type Engine, SCHEMES } from "@/model/databases"

/** The connection string. While the password is hidden, `<password>` stands where it goes: not a
 * value anyone could paste as it is. */
export function connectionUri(database: Database, password?: string) {
  const c = database.connection
  const scheme = SCHEMES[database.engine]
  const secret = password === undefined ? "<password>" : encodeURIComponent(password)
  if (database.engine === "dragonfly")
    return `${scheme}://${c.secretName ? `:${secret}@` : ""}${c.host}:${c.port}`
  const user = c.username ? encodeURIComponent(c.username) : "<username>"
  const options = c.options ? `?${c.options}` : ""
  return `${scheme}://${user}:${secret}@${c.host}:${c.port}/${c.database ?? ""}${options}`
}

/** Whether any program that reaches the database can read and write it. */
export const withoutPassword = ({ engine, app }: Pick<Database, "engine" | "app">) =>
  engine === "dragonfly" && !app

/** How to reach the database from the person's computer with `kubectl` and their own
 * kubeconfig: forward a local port to its Service, read the sign-in from its Secret, and connect
 * to the local port. */
export type Outside = {
  /** `kubectl port-forward` to the database's Service. */
  forward: string
  /** The local port the forward listens on. */
  localPort: number
  /** `kubectl get secret` for each value of the Secret the connection string needs. */
  reads: { label: "username" | "password"; command: string }[]
  /** The connection string on `127.0.0.1`, with `<username>` and `<password>` to fill in. */
  uri: string
}

/** The local port: the database's port moved up by 10000 (5432 becomes 15432), so it does not
 * clash with a database running on the computer itself and stays the same each time. */
const localPortOf = (port: number) => (port + 10000 <= 65535 ? port + 10000 : port)

/** `kubectl get secret` printing one value. A go-template's `base64decode` decodes it in kubectl
 * itself, so the command works the same in PowerShell, zsh and bash, where `base64 -d` does not
 * exist on Windows. A key that is not a plain name is read with `index`. */
const readCommand = (namespace: string, secret: string, key: string) => {
  const value = /^[A-Za-z_][A-Za-z0-9_]*$/.test(key) ? `.data.${key}` : `index .data "${key}"`
  return `kubectl -n ${namespace} get secret ${secret} -o go-template='{{${value} | base64decode}}'`
}

/** The command that opens a port of the person's computer to a Service of `project`. */
export function portForward(project: string, { host, port }: { host: string; port: number }) {
  const service = host.split(".")[0] ?? host
  const localPort = localPortOf(port)
  return {
    forward: `kubectl -n ${project} port-forward svc/${service} ${localPort}:${port}`,
    localPort,
  }
}

/** The `kubectl` steps to reach `database` of `project` from outside the cluster. The project is
 * the namespace, and the host's first label is the Service. */
export function outside(project: string, database: Database): Outside {
  const c = database.connection
  const { forward, localPort } = portForward(project, c)
  const reads: Outside["reads"] = []
  if (c.secretName && !c.username && c.usernameKey)
    reads.push({ label: "username", command: readCommand(project, c.secretName, c.usernameKey) })
  if (c.secretName)
    reads.push({ label: "password", command: readCommand(project, c.secretName, c.passwordKey) })
  const user = c.username ? encodeURIComponent(c.username) : "<username>"
  const address = `127.0.0.1:${localPort}`
  const db = c.database ?? ""
  const uri = (() => {
    switch (database.engine) {
      case "dragonfly":
        return c.secretName ? `redis://:<password>@${address}` : `redis://${address}`
      // The forward reaches one member; the driver must not look for the others, whose
      // addresses work only inside the cluster.
      case "mongodb":
        return `mongodb://${user}:<password>@${address}/${db}?directConnection=true`
      default:
        return `${SCHEMES[database.engine]}://${user}:<password>@${address}/${db}`
    }
  })()
  return {
    forward,
    localPort,
    reads,
    uri,
  }
}

/** The tool an export runs in the primary; Dragonfly has none. */
export const exportTool: Partial<Record<Engine, string>> = {
  postgresql: "pg_dump",
  mongodb: "mongodump",
  mysql: "mysqldump",
  mariadb: "mariadb-dump",
}

/** Where the dump downloads from: the server runs the tool through the person's `pods/exec`. */
export const exportUrl = (project: string, database: Pick<Database, "engine" | "name">) =>
  getExportDatabaseUrl(project, database.engine, database.name)
