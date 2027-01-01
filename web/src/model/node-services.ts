import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { memoryOf, millicoresOf, podsOf } from "@/lib/amount"

import { workloadKey } from "@/model/reservation"
import { collidingNames, menuName } from "@/model/service-actions"

export type ServerColumn = "name" | "replicas" | "cpu" | "memory"
export interface ServerRow {
  key: string
  name: string
  item?: Schemas.NodeService
  replicas?: number
  cpu?: number
  memory?: number
}

function sum(rows: ServerRow[], column: "cpu" | "memory") {
  let total = 0
  for (const row of rows) {
    const value = row[column]
    if (value === undefined) return undefined
    total += value
  }
  return total
}

function row(item: Schemas.NodeService & { showKind?: boolean; kind?: string }): ServerRow {
  const { workload, replicas, usage } = item
  const complete = usage && podsOf(usage) === replicas ? usage : undefined
  return {
    key: workloadKey(workload),
    name: menuName({ ...workload, kind: item.kind ?? workload.kind, showKind: item.showKind }),
    item,
    replicas,
    cpu: millicoresOf(complete),
    memory: memoryOf(complete),
  }
}

export function serverServices(data: Schemas.NodeServices) {
  const items = data.items.filter((i) => !i.component)
  const workloads = items.map((i) => i.workload)
  const collision = collidingNames(workloads)
  const sameKind = collidingNames(workloads, (w) => [w.namespace, w.kind, w.name].join("/"))
  return items.map((item) => {
    const showKind = collision(item.workload)
    const actions = item.actions && {
      ...item.actions,
      showKind,
      elsewhere: data.podScan === "complete" ? item.actions.elsewhere : undefined,
    }
    const { group, kind } = item.workload
    return {
      ...item,
      showKind,
      kind: sameKind(item.workload) ? `${kind}.${group}` : kind,
      actions,
    }
  })
}

export function serverRows(t: Translate, data: Schemas.NodeServices): ServerRow[] {
  const services = serverServices(data).map(row)
  const parts = data.items.filter((i) => i.component).map(row)
  const complete = data.podScan === "complete" && !data.errors.length && !data.usageError
  const components: ServerRow = {
    key: "components",
    name: t("server.services.components"),
    cpu: complete ? sum(parts, "cpu") : undefined,
    memory: complete ? sum(parts, "memory") : undefined,
  }
  const rows = [...services, components]
  const left = (column: "cpu" | "memory", total?: number) => {
    const used = sum(rows, column)
    return total === undefined || used === undefined || used > total ? undefined : total - used
  }
  return [
    ...rows,
    {
      key: "system",
      name: t("node.system"),
      cpu: left("cpu", millicoresOf(data.nodeUsage)),
      memory: left("memory", memoryOf(data.nodeUsage)),
    },
  ]
}

export function sortedRows(rows: ServerRow[], column: ServerColumn, descending: boolean) {
  return rows.toSorted((a, b) => {
    const x = a[column],
      y = b[column]
    if (x === undefined && y !== undefined) return 1
    if (y === undefined && x !== undefined) return -1
    const diff =
      typeof x === "number" && typeof y === "number" ? x - y : a.name.localeCompare(b.name)
    return (descending ? -diff : diff) || a.key.localeCompare(b.key)
  })
}
