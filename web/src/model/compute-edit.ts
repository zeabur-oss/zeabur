// A service's replicas and each container's CPU and memory as typed, and the changes that save them.
import type { Schemas } from "@/api/client"
import { aboveLimit, isAmount, parseAmount, type Dimension } from "@/lib/amount"
import type { Service } from "@/model/service"
import type { TypedAmounts } from "@/model/usage-warning"

type Change = Schemas.Change

export interface Compute {
  /** Absent for a kind that has no replica count. */
  replicas?: string
  containers: ({ name: string } & TypedAmounts)[]
}

export type ComputeProblem = "replicas" | "quantity" | "aboveLimit"

export const amountKeys = ["cpuRequest", "memoryRequest", "cpuLimit", "memoryLimit"] as const
export type AmountKey = (typeof amountKeys)[number]

export const dimensionOf = (key: AmountKey): Dimension => (key.startsWith("cpu") ? "cpu" : "bytes")

export function computeOf(service: Pick<Service, "kind" | "replicas" | "containers">): Compute {
  return {
    replicas:
      service.kind === "Deployment" || service.kind === "StatefulSet"
        ? String(service.replicas?.desired ?? 1)
        : undefined,
    containers: service.containers
      .filter((c) => !c.init)
      .map((c) => ({
        name: c.name,
        cpuRequest: c.resources?.requests?.cpu ?? "",
        memoryRequest: c.resources?.requests?.memory ?? "",
        cpuLimit: c.resources?.limits?.cpu ?? "",
        memoryLimit: c.resources?.limits?.memory ?? "",
      })),
  }
}

export const replicasProblem = (replicas: string): ComputeProblem | undefined =>
  /^\d+$/.test(replicas) && Number(replicas) <= 1000 ? undefined : "replicas"

export function amountProblem(amounts: TypedAmounts, key: AmountKey): ComputeProblem | undefined {
  if (!isAmount(amounts[key], dimensionOf(key))) return "quantity"
  if (key === "cpuRequest" && aboveLimit(amounts.cpuRequest, amounts.cpuLimit, "cpu"))
    return "aboveLimit"
  if (key === "memoryRequest" && aboveLimit(amounts.memoryRequest, amounts.memoryLimit, "bytes"))
    return "aboveLimit"
  return undefined
}

export const exceededMemoryMax = (limit: string, before?: string, maximum?: number) =>
  limit !== before && maximum !== undefined && (parseAmount(limit, "bytes") ?? 0) > maximum
    ? maximum
    : undefined

export const computeValid = (
  { replicas, containers }: Compute,
  maximum?: number,
  before?: Compute,
) =>
  (replicas === undefined || !replicasProblem(replicas)) &&
  containers.every(
    (c, i) =>
      amountKeys.every((key) => !amountProblem(c, key)) &&
      exceededMemoryMax(c.memoryLimit, before?.containers[i]?.memoryLimit, maximum) === undefined,
  )

const boundOf = {
  cpuRequest: ["requests", "cpu"],
  memoryRequest: ["requests", "memory"],
  cpuLimit: ["limits", "cpu"],
  memoryLimit: ["limits", "memory"],
} as const satisfies Record<AmountKey, unknown>

export function computeChanges(
  workload: Schemas.WorkloadRef,
  before: Compute,
  after: Compute,
): Change[] {
  const resources = after.containers.flatMap((c, i): Change[] => {
    const edited = amountKeys.filter((key) => c[key].trim() !== before.containers[i]?.[key])
    if (edited.length === 0) return []
    const amounts: Record<"requests" | "limits", Record<string, string | null>> = {
      requests: {},
      limits: {},
    }
    for (const key of edited) {
      const [bound, resource] = boundOf[key]
      amounts[bound][resource] = c[key].trim() || null
    }
    return [{ op: "resources", workload, container: c.name, ...amounts }]
  })
  return after.replicas === undefined || after.replicas === before.replicas
    ? resources
    : [{ op: "scale", workload, replicas: Number(after.replicas) }, ...resources]
}
