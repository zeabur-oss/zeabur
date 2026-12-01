// One builder per schema a test builds: complete defaults, checked against the schema, and
// overrides. A schema that gains a required field fails here, not in each test.
import type { Schemas } from "@/api/client"

export const origin = (kind: string, name: string): Schemas.Origin => ({ kind, name })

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
    group: "",
    kind,
    name,
    namespace: "shop",
    origin: origin(kind, name),
    phase: "Running",
    provenance: { warnBeforeEdit: false },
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
  fix: { id: "fix", kind: "plan" },
  message: { key: "gap" },
  rule: "r",
  severity: "warning",
  subject: origin("Deployment", "web"),
  ...over,
})

export const diagnosis = (over: Partial<Schemas.Diagnosis> = {}): Schemas.Diagnosis => ({
  cause: { key: "cause" },
  evidence: [],
  fix: { key: "fix" },
  group: "pod",
  kind: "crashLoop",
  pods: [],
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
  pods: [],
  state: "available",
  unreadable: [],
  ...over,
})

export const plannedObject = (
  over: Partial<Schemas.PlannedObject> = {},
): Schemas.PlannedObject => ({
  changes: [],
  owners: [],
  target: { apiVersion: "apps/v1", kind: "Deployment", name: "web", plural: "deployments" },
  write: { type: "create", body: {} },
  ...over,
})
