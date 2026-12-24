// One server: what is wrong with it, how full it is, what runs on it, and the facts about it.
import { serverState } from "@/components/server-state"
import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import ArrowLeftIcon from "~icons/ph/arrow-left"

import type { Schemas } from "@/api/client"
import { clusterProblemsQuery, nodesQuery, upgradesQuery } from "@/api/queries"
import { ClusterProblem } from "@/components/cluster-problem"
import { NodeShellPods } from "@/components/node-shell"
import { LoadingRows } from "@/components/page"
import { Entry, Fact, Facts, Sheet } from "@/components/section"
import { StatusPill } from "@/components/status"
import { UnreachableBanner } from "@/components/unreachable"
import { useSentence, useT, type Translate } from "@/i18n"
import { podsOf } from "@/lib/amount"
import { useQuantityFormat } from "@/lib/quantity"
import { cn } from "@/lib/utils"
import {
  MEMORY_PARTS,
  memoryParts,
  memoryPressure,
  memoryScale,
  nodeFill,
  nodeReserved,
  systemName,
} from "@/model/node-health"
import { AttentionEntry, nodeItems } from "@/routes/cluster/attention"
import { NotListed } from "@/routes/cluster/forbidden"
import { Section } from "@/routes/cluster/section"
import { AddServer } from "@/routes/cluster/server-add"
import {
  CopyAddress,
  fullTone,
  managesCluster,
  NotMeasured,
  ROOMS,
  ServerActions,
  useFillText,
} from "@/routes/cluster/server-parts"
import { RunningServices } from "@/routes/cluster/server-services"
import { Notes } from "@/routes/cluster/servers"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { MeterStack, meterPartTone } from "@zeabur-oss/design-system/components/meter"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { Stat, StatGroup } from "@zeabur-oss/design-system/components/stat"

type NodeView = Schemas.NodeView

const route = getRouteApi("/cluster/servers/$server")

export function ServerPage() {
  const t = useT()
  const { server } = route.useParams()
  const nodes = useQuery(nodesQuery)
  const node = nodes.data?.items.find((n) => n.name === server)
  return (
    <PageColumn gap="lg" className="my-6 md:my-8">
      <div className="flex flex-col gap-2">
        <Link
          to="/cluster"
          className={cn(buttonVariants({ variant: "ghost", size: "sm" }), "-ml-2 self-start")}
        >
          <ArrowLeftIcon aria-hidden="true" data-icon="inline-start" />
          {t("shell.cluster")}
        </Link>
        <PageHeader
          title={<span translate="no">{server}</span>}
          badges={node ? <State node={node} /> : undefined}
          actions={node ? <ServerActions node={node} onPage /> : undefined}
        />
      </div>
      <UnreachableBanner />
      {nodes.isPending ? (
        <LoadingRows label={t("common.loading")} rows={3} />
      ) : nodes.isError ? (
        <NotListed error={nodes.error} what={t("cluster.whatNodes")} resource="nodes" />
      ) : node ? (
        <Server node={node} data={nodes.data} />
      ) : (
        <p className="text-secondary">{t("node.notFound", server)}</p>
      )}
    </PageColumn>
  )
}

function State({ node }: { node: NodeView }) {
  const { health, words } = serverState(useT(), node)
  return <StatusPill health={health}>{words}</StatusPill>
}

function Server({ node, data }: { node: NodeView; data: Schemas.NodeList }) {
  const t = useT()
  return (
    <>
      <Wrong node={node} data={data} />
      <div className="flex flex-col gap-3">
        <Room node={node} />
        {memoryPressure(node) ? (
          <p className="type-meta text-fail-strong">{t("node.memory.pressure")}</p>
        ) : null}
        <Notes data={data} />
        <NodeShellPods node={node.name} />
      </div>
      <RunningServices server={node.name} />
      <Section id="server-system" title={t("node.system")}>
        <SystemFacts node={node} />
      </Section>
    </>
  )
}

const MAINTENANCE = new Set<Schemas.NodeIssueKind>(["cordoned", "draining", "maintenance"])

/** Whether its replicas stay, are leaving or have left. */
function maintenanceText(t: Translate, node: NodeView, kind: Schemas.NodeIssueKind): string {
  const pinned = node.pinnedPods ?? 0
  const stays = pinned > 0 ? t("node.pinnedLeft", pinned) : undefined
  if (kind === "draining")
    return t("common.sentences", [
      t("server.leaving", node.movablePods ?? 0),
      stays,
      t("node.draining.fix"),
    ])
  if (kind === "maintenance")
    return t("common.sentences", [t("node.maintenance.why"), stays ?? t("node.maintenance.off")])
  return t("server.kept")
}

/** The problems and the maintenance of this server, from the lists the cluster page shows. */
function Wrong({ node, data }: { node: NodeView; data: Schemas.NodeList }) {
  const t = useT()
  const write = useSentence()
  const here = (at: { name: string }) => at.name === node.name
  const problems =
    useQuery(clusterProblemsQuery).data?.items.filter((problem) => problem.nodes?.some(here)) ?? []
  const items = nodeItems(t, write, {
    attention: data.attention.flatMap((group) => {
      const nodes = group.nodes.filter((at) => at.node === node.name)
      return nodes.length > 0 && !MAINTENANCE.has(group.kind) ? [{ ...group, nodes }] : []
    }),
  })
  const maintenance = node.issues.find((issue) => MAINTENANCE.has(issue.kind))
  if (problems.length + items.length === 0 && !maintenance) return null
  return (
    <Sheet>
      {problems.map((problem) => (
        <ClusterProblem key={problem.id} problem={problem} on="server" />
      ))}
      {items.map((item) => (
        <AttentionEntry key={item.key} item={{ ...item, link: <AddServer nodes={data.items} /> }} />
      ))}
      {maintenance ? (
        <Entry health={maintenance.health} title={t("server.noNew")}>
          <p className="text-pretty text-secondary">{maintenanceText(t, node, maintenance.kind)}</p>
        </Entry>
      ) : null}
    </Sheet>
  )
}

function Room({ node }: { node: NodeView }) {
  const t = useT()
  const text = useFillText()
  const placed = podsOf(node.requests)
  const most = podsOf(node.allocatable)
  return (
    <StatGroup className="grid-cols-2 sm:grid-cols-2 lg:grid-cols-4">
      {ROOMS.map((room) => {
        const fill = nodeFill(node, room)
        return (
          <Stat
            key={room}
            label={t(`cluster.${room}`)}
            value={
              fill ? <span className={fullTone(fill)}>{text.share(fill)}</span> : <NotMeasured />
            }
            hint={fill ? text.amounts(room, fill) : undefined}
          />
        )
      })}
      <Stat
        label={t("cluster.pods")}
        value={placed ?? <NotMeasured />}
        hint={most ? t("node.atMost", most) : undefined}
      />
    </StatGroup>
  )
}

function SystemFacts({ node }: { node: NodeView }) {
  const t = useT()
  const skew = useQuery(upgradesQuery).data?.skew.find((s) => s.node === node.name)
  const roles = [
    node.restricted ? t("node.restricted") : t("node.runsServices"),
    managesCluster(node) ? t("node.managesCluster") : "",
  ].filter(Boolean)
  // Kubernetes sets those under this prefix for the node's state, which the page says in words.
  const taints = node.taints.filter((taint) => !taint.key.startsWith("node.kubernetes.io/"))
  return (
    <Sheet>
      <Facts>
        <MemoryFact node={node} />
        <ReservedFact node={node} />
        <Fact label={t("node.purpose")}>
          <span>
            {roles.join(t("common.sep"))}
            {taints.length > 0 ? (
              <span className="block type-mono text-secondary" translate="no">
                {taints.map((taint) => `${taint.key}:${taint.effect}`).join(", ")}
              </span>
            ) : null}
          </span>
        </Fact>
        <Fact label={t("node.version")}>
          <span>
            <span className="type-mono" translate="no">
              {node.kubeletVersion}
            </span>
            {skew ? (
              <span
                className={cn(
                  "block type-meta",
                  skew.unsupported ? "text-fail-strong" : "text-warn-strong",
                )}
              >
                {skew.unsupported ? t("cluster.skewUnsupported") : t("cluster.skewMixed")}
              </span>
            ) : null}
          </span>
        </Fact>
        <Fact label={t("node.os")}>
          <span translate="no">
            {[systemName(node.osImage), node.architecture].join(t("common.sep"))}
            <span className="block type-meta text-secondary">
              {[node.kernelVersion, node.containerRuntime].join(t("common.sep"))}
            </span>
          </span>
        </Fact>
        <Fact label={t("node.address")}>
          {node.internalIp ? <CopyAddress address={node.internalIp} /> : <NotMeasured />}
        </Fact>
      </Facts>
    </Sheet>
  )
}

/** The parts of the memory, which add up to the machine's. */
function MemoryFact({ node }: { node: NodeView }) {
  const t = useT()
  const { memory } = useQuantityFormat()
  const parts = memoryParts(node)
  if (!parts) return null
  const shown = MEMORY_PARTS.map((part, i) => ({
    part,
    text: t(`node.memory.${part}`, memory(parts[i] ?? 0)),
  }))
  const { reserve } = memoryScale(node)
  return (
    <Fact label={t("node.memory.parts")}>
      <div className="flex min-w-0 flex-1 flex-col gap-2 py-1">
        <MeterStack
          size="sm"
          parts={parts}
          label={shown.map(({ text }) => text).join(t("common.sep"))}
        />
        <ul aria-hidden="true" className="flex flex-wrap gap-x-4 gap-y-0.5 type-meta">
          {shown.map(({ part, text }, i) => (
            <li key={part} className="flex items-center gap-1.5">
              <span className={cn("size-2 shrink-0 rounded-full", meterPartTone(i))} />
              {text}
            </li>
          ))}
        </ul>
        {reserve > 0 ? (
          <p className="type-meta text-secondary">{t("node.memory.reserve", memory(reserve))}</p>
        ) : null}
      </div>
    </Fact>
  )
}

/** What replicas reserve, which decides whether new ones fit. */
function ReservedFact({ node }: { node: NodeView }) {
  const t = useT()
  const text = useFillText()
  const { percent } = useQuantityFormat()
  const rows = (["memory", "cpu"] as const).flatMap((room): ReactNode[] => {
    const fill = nodeReserved(node, room)
    if (!fill) return []
    return [
      <span key={room} className="flex flex-wrap gap-x-2">
        <span className={fill.share >= 1 ? "text-warn-strong" : undefined}>
          {t(`cluster.${room}`)} {percent(fill.share)}
        </span>
        <span className="text-secondary">{text.amounts(room, fill)}</span>
      </span>,
    ]
  })
  if (rows.length === 0) return null
  return (
    <Fact label={t("node.reservedRoom")}>
      <div className="flex flex-col gap-0.5 py-1">
        {rows}
        <p className="type-meta text-secondary">{t("node.reservedRoom.note")}</p>
      </div>
    </Fact>
  )
}
