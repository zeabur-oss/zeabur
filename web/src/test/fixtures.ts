// One builder per schema a test builds: complete defaults, checked against the schema, and
// overrides. A schema that gains a required field fails here, not in each test.
import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"

export const origin = (kind: string, name: string): Schemas.ObjectReference => ({ kind, name })

export const pod = (over: Partial<Schemas.PodSummary> = {}): Schemas.PodSummary => ({
  containers: [],
  health: "ok",
  id: "Pod/pod",
  name: "pod",
  origin: origin("Pod", "pod"),
  phase: "Running",
  ready: true,
  restarts: 0,
  ...over,
})

export const service = (over: Partial<Schemas.Service> = {}): Schemas.Service => {
  const kind = over.kind ?? "Deployment"
  const name = over.name ?? "web"
  return {
    kind,
    name,
    namespace: "shop",
    origin: origin(kind, name),
    readiness: { status: "current", reason: "available" },
    provenance: {},
    containers: [],
    endpointNames: [],
    id: `${kind}/${name}`,
    pods: [],
    role: "web",
    routeNames: [],
    status: { health: "ok", word: "ready" },
    ...over,
  } satisfies Schemas.Service
}

export const project = (over: Partial<Schemas.Project> = {}): Schemas.Project => ({
  connections: [],
  endpoints: [],
  namespace: "shop",
  resources: [],
  routes: [],
  services: [],
  ...over,
})

export const gap = (over: Partial<Schemas.Gap> = {}): Schemas.Gap => ({
  citations: [],
  fix: { type: "manual" },
  message: { key: "gap" },
  rule: "resource-limits",
  severity: "warning",
  subject: origin("Deployment", "web"),
  ...over,
})

export const listedGap = (over: Partial<Schemas.ListedGap> = {}): Schemas.ListedGap => ({
  ...gap(over),
  about: "Deployment/web",
  group: "outage",
  skipped: false,
  ...over,
})

export const diagnosis = (over: Partial<Schemas.Diagnosis> = {}): Schemas.Diagnosis => ({
  cause: { key: "cause" },
  evidence: [],
  fault: { layer: "code", fixer: "you" },
  fix: { key: "fix" },
  kind: "crashLoop",
  pods: [],
  remedy: "readLogs",
  severity: "fail",
  why: { key: "why" },
  ...over,
})

export const owner = (over: Partial<Schemas.Owner> = {}): Schemas.Owner => ({
  apiVersion: "v1",
  id: "Owner/owner",
  kind: "Owner",
  metadata: { name: "owner" },
  rollup: "ok",
  ...over,
})

export const projectUsage = (over: Partial<Schemas.ProjectUsage> = {}): Schemas.ProjectUsage => ({
  id: "shop",
  pods: { items: [] },
  ...over,
})

export const kubeObject = (over: Partial<Schemas.KubeObject> = {}): Schemas.KubeObject => ({
  apiVersion: "apps/v1",
  kind: "Deployment",
  metadata: { name: "web" },
  ...over,
})

export const ownerReference = (
  over: Partial<Schemas.OwnerReference> = {},
): Schemas.OwnerReference => ({
  apiVersion: "apps/v1",
  kind: "ReplicaSet",
  name: "owner",
  uid: "owner-uid",
  controller: true,
  ...over,
})

export const plannedObject = (
  over: Partial<Schemas.PlannedObject> = {},
): Schemas.PlannedObject => ({
  changes: [],
  owners: [],
  target: { apiVersion: "apps/v1", kind: "Deployment", name: "web", plural: "deployments" },
  write: { type: "create", body: kubeObject() },
  ...over,
})

export const s3Destination = (
  over: Partial<Schemas.S3Destination> = {},
): Schemas.S3Destination => ({
  bucket: "backups",
  caCert: "",
  endpoint: "https://r2.test",
  name: "r2",
  origin: origin("ConfigMap", "r2"),
  prefix: "prod",
  region: "auto",
  ...over,
})

export const containerStatus = (
  over: Partial<Schemas.ContainerStatusSummary> = {},
): Schemas.ContainerStatusSummary => ({
  name: "app",
  ready: true,
  restarts: 0,
  ...over,
})

export const build = (over: Partial<Schemas.ProjectBuild> = {}): Schemas.ProjectBuild => ({
  archive: false,
  awaitingUpload: false,
  env: [],
  envSecret: "build-build-env",
  keelWebhooks: [],
  name: "build",
  outOfMemory: false,
  readiness: { status: "current", reason: "ready" },
  conditions: [],
  suspended: false,
  ...over,
})

export const buildRun = (over: Partial<Schemas.ProjectBuildRun> = {}): Schemas.ProjectBuildRun => ({
  build: "build",
  containers: [],
  health: "ok",
  name: "run",
  phases: [],
  tags: [],
  ...over,
})

export const echoT: Translate = (key: string, ...args: unknown[]) =>
  args.length > 0 ? `${key}(${args.join(", ")})` : key

export const envVar = (over: Partial<Schemas.EnvVar> = {}): Schemas.EnvVar => ({
  name: "VAR",
  origin: origin("Container", "web"),
  source: { kind: "Literal" },
  ...over,
})

export const container = (over: Partial<Schemas.Container> = {}): Schemas.Container => ({
  env: [],
  importedEnv: [],
  mounts: [],
  name: "web",
  origin: origin("Container", over.name ?? "web"),
  ...over,
})

export const importedEnv = (over: Partial<Schemas.ImportedEnv> = {}): Schemas.ImportedEnv => ({
  origin: origin("Container", "web"),
  readOnly: false,
  source: { kind: "ConfigMap", name: "settings" },
  ...over,
})

export const mount = (over: Partial<Schemas.Mount> = {}): Schemas.Mount => ({
  category: "config",
  kind: "ConfigMap",
  mountPath: "/etc/config",
  name: "config",
  origin: origin("Container", "web"),
  ...over,
})

export const routeRule = (over: Partial<Schemas.RouteRule> = {}): Schemas.RouteRule => ({
  origin: origin("Ingress", "public"),
  service: "web",
  ...over,
})

export const route = (over: Partial<Schemas.Route> = {}): Schemas.Route => ({
  backends: [],
  hostnames: [],
  name: "public",
  origin: origin("Ingress", over.name ?? "public"),
  provenance: {},
  rules: [],
  ...over,
})

export const database = (over: Partial<Schemas.Database> = {}): Schemas.Database => ({
  provenance: {},
  apiGroup: "postgresql.cnpg.io",
  apiGroupVersion: "v1",
  apiVersion: "postgresql.cnpg.io/v1",
  backups: { ready: false, runs: [], schedules: [], standing: { state: "off", health: "warn" } },
  claims: [],
  connection: { host: "pg-rw.shop.svc", passwordKey: "password", port: 5432, secretName: "pg-app" },
  engine: "postgresql",
  kind: "Cluster",
  members: 1,
  name: "pg",
  origin: origin("Cluster", over.name ?? "pg"),
  pods: [],
  provider: "cloudnative-pg",
  ready: 1,
  resource: "clusters",
  status: { health: "ok", word: "ready" },
  conditions: [],
  ...over,
})

export const backupSchedule = (
  over: Partial<Schemas.BackupSchedule> = {},
): Schemas.BackupSchedule => ({
  cron: "0 3 * * *",
  name: "shop/backup",
  paused: false,
  provider: "",
  targets: [],
  ...over,
})

export const eventView = (over: Partial<Schemas.EventView> = {}): Schemas.EventView => ({
  count: 1,
  id: "event",
  note: "",
  origin: origin("Event", "event"),
  reason: "Reason",
  type: "Normal",
  ...over,
})

export const objectSummary = (
  over: Partial<Schemas.ObjectSummary> = {},
): Schemas.ObjectSummary => ({
  id: "object",
  name: "object",
  ...over,
})

export const objectKind = (over: Partial<Schemas.ObjectKind> = {}): Schemas.ObjectKind => ({
  access: { allowed: true },
  curated: false,
  generated: false,
  group: "",
  items: [],
  kind: "Secret",
  listed: true,
  resource: "secrets",
  version: "v1",
  ...over,
})

export const objectList = (over: Partial<Schemas.ObjectList> = {}): Schemas.ObjectList => ({
  id: "objects",
  items: [],
  scanned: true,
  errors: [],
  ...over,
})

export const falcoAlert = (over: Partial<Schemas.FalcoAlert> = {}): Schemas.FalcoAlert => ({
  origin: origin("Pod", "web"),
  output: "alert",
  rule: "Terminal shell in container",
  severity: "high",
  source: "syscall",
  ...over,
})

export const componentPlan = (
  over: Partial<Schemas.ComponentPlan> = {},
): Schemas.ComponentPlan => ({
  action: "install",
  catalogVersion: "v1",
  checks: [],
  components: [],
  done: false,
  leftovers: [],
  releases: [],
  secrets: [],
  steps: [],
  warnings: [],
  ...over,
})

const notInstalled: Schemas.Status = {
  code: 404,
  reason: "NotFound",
  message: "the server could not find the requested resource",
}

/** As when Zeabur Builder is not installed. */
export const projectBuilds = (
  over: Partial<Schemas.ProjectBuilds> = {},
): Schemas.ProjectBuilds => ({
  building: false,
  builds: [],
  keelWebhook: "http://keel.test/webhook",
  runs: { error: notInstalled },
  error: notInstalled,
  errors: [],
  ...over,
})

export const fetching = (answer: () => Response): typeof fetch =>
  Object.assign(async () => answer(), { preconnect: fetch.preconnect })

export const capability = (over: Partial<Schemas.Capability> = {}): Schemas.Capability => ({
  components: [],
  evidence: [],
  existing: false,
  installations: [],
  name: "capability",
  ...over,
})

/** The value at `path` in a manifest, for the assertion that follows to check. */
export function at(value: unknown, ...path: (string | number)[]): unknown {
  let found = value
  for (const key of path) {
    if (typeof found !== "object" || found === null) return undefined
    found = Reflect.get(found, key)
  }
  return found
}

const templateInput = (name: string, schema: Schemas.InputSchema): Schemas.TemplateInput => ({
  name,
  description: "",
  required: false,
  schema,
})

/** A Zeabur Catalog template with `inputs`. */
const catalogTemplate = (
  id: string,
  inputs: Schemas.TemplateInput[],
  over: Partial<Schemas.TemplateView> = {},
): Schemas.TemplateView => ({
  id,
  name: id,
  tagline: "",
  license: "",
  homepage: "",
  version: "1",
  revision: "r1",
  labels: {},
  requires: [],
  services: [],
  requests: {},
  summary: "",
  risks: [],
  needsDomain: false,
  needsClusterIssuer: false,
  inputs,
  ...over,
})

const text = (value: string): Schemas.InputSchema => ({ type: "string", default: value })

/** Zeabur Catalog's `postgresql` template, with the inputs the database form fills. */
export const postgresTemplate = (over: Partial<Schemas.TemplateView> = {}): Schemas.TemplateView =>
  catalogTemplate(
    "postgresql",
    [
      templateInput("name", { type: "string", default: "postgresql" }),
      templateInput("version", { type: "integer", enum: [16, 17, 18, 19], default: 18 }),
      templateInput("members", { type: "integer", minimum: 1, maximum: 5, default: 1 }),
      templateInput("storage", {
        type: "string",
        pattern: "^[1-9][0-9]{0,5}(Mi|Gi|Ti)$",
        default: "5Gi",
      }),
      templateInput("storageClass", { type: "string" }),
      templateInput("cpuRequest", text("100m")),
      templateInput("cpuLimit", text("1")),
      templateInput("memory", text("512Mi")),
    ],
    { name: "PostgreSQL", license: "PostgreSQL AND Apache-2.0", version: "18", ...over },
  )

/** Zeabur Catalog's templates of the other engines and of object storage, with their resource
 * and disk inputs. */
export const engineTemplates = (): Schemas.TemplateView[] => [
  catalogTemplate(
    "mongodb",
    [
      templateInput("updates", {
        type: "string",
        enum: ["8.0-recommended", "7.0-recommended", "disabled"],
        default: "8.0-recommended",
      }),
      templateInput("members", { type: "integer", enum: [1, 3, 5], default: 1 }),
      templateInput("storage", text("10Gi")),
      templateInput("cpuRequest", text("100m")),
      templateInput("cpuLimit", text("1")),
      templateInput("memory", text("1Gi")),
    ],
    { version: "8.0.32-14" },
  ),
  catalogTemplate("mysql", [
    templateInput("storage", text("10Gi")),
    templateInput("cpuRequest", text("100m")),
    templateInput("cpuLimit", text("1")),
    templateInput("memoryRequest", text("512Mi")),
    templateInput("memoryLimit", text("1Gi")),
  ]),
  catalogTemplate(
    "mariadb",
    [
      templateInput("version", text(`docker.io/mariadb:12.3.3@sha256:${"a".repeat(64)}`)),
      templateInput("storage", text("10Gi")),
      templateInput("cpuRequest", text("100m")),
      templateInput("cpuLimit", text("1")),
      templateInput("memory", text("512Mi")),
    ],
    { version: "12.3.3" },
  ),
  catalogTemplate("dragonfly", [
    templateInput("storage", text("2Gi")),
    templateInput("cpuRequest", text("100m")),
    templateInput("cpuLimit", text("1")),
    templateInput("memory", text("384Mi")),
  ]),
  catalogTemplate("seaweedfs", [templateInput("storage", text("10Gi"))]),
]
