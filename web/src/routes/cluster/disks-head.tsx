// What stands over the disks of the cluster: the servers that run out of space, as the server
// diagnoses them, and the room of each server.
import { useQuery } from "@tanstack/react-query"

import { toProblem, type Schemas } from "@/api/client"
import { nodesQuery } from "@/api/queries"
import { GroupRow } from "@/components/group"
import { Problem } from "@/components/problem"
import { FoldedRows, Section } from "@/components/section"
import { StatusDot } from "@/components/status"
import { useSentence, useT, type Sentence } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
import type { Health } from "@/model/service"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"

/** More servers than this fold. */
const SHOWN = 6

const DISK: Partial<Record<Schemas.NodeIssueKind, string>> = {
  diskFull: "nodeDiskFull",
  diskPressure: "nodeDiskPressure",
}

/** What the cluster's problems say of the servers of `group`; nothing when it is not about disks. */
export function diskWarning(group: Schemas.NodeIssueGroup) {
  const name = DISK[group.kind]
  const [first] = group.nodes
  if (!name || !first) return undefined
  const share = first.issues.find((i) => i.kind === group.kind)?.share
  const params: Record<string, string> = {
    node: first.node,
    nodes: `${group.nodes.length}`,
    severity: group.health === "warn" ? "warn" : "fail",
    ...(share == null ? {} : { percent: `${Math.round(share * 100)}` }),
  }
  const sentence = (part: string): Sentence => ({ key: `diagnosis.${name}.${part}`, params })
  return {
    key: `${name}/${first.node}`,
    health: group.health,
    /** The server, when it is only one. */
    server: group.nodes.length === 1 ? first.node : undefined,
    cause: sentence("cause"),
    why: sentence("why"),
  }
}

export function DiskWarnings({
  choose,
}: {
  /** Shows the disks of one server; absent when there is only one, or no list of disks. */
  choose?: (server: string) => void
}) {
  const t = useT()
  const write = useSentence()
  const groups = useQuery(nodesQuery).data?.attention ?? []
  const found = groups.flatMap((group) => diskWarning(group) ?? [])
  if (found.length === 0) return null
  return (
    <Card variant="list">
      {found.map(({ key, health, server, cause, why }) => (
        <GroupRow
          key={key}
          lead={<StatusDot health={health} className="shrink-0" />}
          title={write(cause)}
          sub={write(why)}
        >
          {choose && server !== undefined ? (
            <Button variant="outline" size="sm" onClick={() => choose(server)}>
              {t("disk.cluster.view", server)}
            </Button>
          ) : null}
        </GroupRow>
      ))}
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
