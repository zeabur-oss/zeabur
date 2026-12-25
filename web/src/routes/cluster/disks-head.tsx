// What stands over the disks of the cluster: the servers that run out of space, as the server
// diagnoses them, and the room of each server.
import { useQuery } from "@tanstack/react-query"

import { toProblem, type Schemas } from "@/api/client"
import { clusterProblemsQuery, nodesQuery } from "@/api/queries"
import { GroupRow } from "@/components/group"
import { Problem } from "@/components/problem"
import { FoldedRows, Section } from "@/components/section"
import { StatusDot } from "@/components/status"
import { useSentence, useT } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
import type { Health } from "@/model/service"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"

/** More servers than this fold. */
const SHOWN = 6

const DISK = new Set<Schemas.DiagnosisKind>(["nodeDiskFull", "nodeDiskPressure"])

export function DiskWarnings({
  choose,
}: {
  /** Shows the disks of one server; absent when there is only one. */
  choose?: (server: string) => void
}) {
  const t = useT()
  const write = useSentence()
  const problems = useQuery(clusterProblemsQuery).data?.items ?? []
  const found = problems.filter((p) => !p.project && DISK.has(p.diagnosis.kind))
  if (found.length === 0) return null
  return (
    <Card variant="list">
      {found.map(({ id, diagnosis, nodes = [] }) => {
        const server = nodes.length === 1 ? nodes[0]?.name : undefined
        return (
          <GroupRow
            key={id}
            lead={<StatusDot health={diagnosis.severity} className="shrink-0" />}
            title={write(diagnosis.cause)}
            sub={write(diagnosis.why)}
          >
            {choose && server !== undefined ? (
              <Button variant="outline" size="sm" onClick={() => choose(server)}>
                {t("disk.cluster.view", server)}
              </Button>
            ) : null}
          </GroupRow>
        )
      })}
    </Card>
  )
}

export interface ServerDisk {
  name: string
  disk?: Schemas.DiskUsage | null
  health: Health
}

/** Each server's disk, the one with the least left first. */
export function serverDisks(nodes: Schemas.NodeView[]): ServerDisk[] {
  const left = (server: ServerDisk) => server.disk?.availableBytes ?? Number.MAX_SAFE_INTEGER
  return nodes
    .map((node): ServerDisk => {
      const issue = node.issues.find((i) => i.kind === "diskFull" || i.kind === "diskPressure")
      return {
        name: node.name,
        disk: node.disk,
        health: issue?.health ?? (node.disk ? "ok" : "idle"),
      }
    })
    .toSorted((a, b) => left(a) - left(b) || a.name.localeCompare(b.name))
}

export function ServerRooms({ servers }: { servers: ServerDisk[] }) {
  const t = useT()
  const { memory } = useQuantityFormat()
  const nodes = useQuery(nodesQuery)
  if (nodes.error && !nodes.data) return <Problem error={toProblem(nodes.error)} />
  if (servers.length === 0) return null
  return (
    <Section id="disk-servers" title={t("cluster.nodes")}>
      <FoldedRows items={servers} limit={SHOWN} keyOf={(server) => server.name}>
        {({ name, disk, health }) => (
          <GroupRow
            lead={<StatusDot health={health} className="shrink-0" />}
            title={<span translate="no">{name}</span>}
            sub={
              disk
                ? t(
                    "disk.cluster.use",
                    memory(disk.capacityBytes - disk.availableBytes),
                    memory(disk.capacityBytes),
                  )
                : undefined
            }
          >
            <span className="type-body text-secondary tabular-nums">
              {disk ? t("disk.cluster.left", memory(disk.availableBytes)) : "—"}
            </span>
          </GroupRow>
        )}
      </FoldedRows>
    </Section>
  )
}
