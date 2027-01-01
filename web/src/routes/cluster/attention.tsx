// What in the cluster calls for maintenance although nothing is broken: end of support, version
// skew, nodes that take no new replicas, components behind. Each item says what happens because of
// it and what to do; the same outcome on many nodes is one item. The cluster page lists them under
// the problems, and Home counts them.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import { isStatus, isUnreachable, type Schemas } from "@/api/client"
import { capabilitiesQuery, upgradesQuery } from "@/api/queries/cluster"
import { clusterProblemsQuery } from "@/api/queries/problems"
import { nodesQuery } from "@/api/queries/nodes"
import {
  eolItem,
  skewItem,
  useReleaseAttention,
  type ClusterItem,
} from "@/components/cluster-attention"
import { ServersLink } from "@/components/cluster-problem"
import { useSentence, useT, type Sentence, type Translate } from "@/i18n"
import { useDate } from "@/lib/date"
import { healthRank } from "@/model/service"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"

export interface Attention {
  /** The cluster's own problems, those of no project. */
  problems: Schemas.ListedProblem[]
  items: ClusterItem[]
  pending: boolean
  missing: string[]
  /** No read got an answer because the cluster does not answer. */
  unreachable: boolean
}

/** What to do about nodes that limit what they take next: what, then what follows and the next
 * step. */
function nodeNotice(
  t: Translate,
  write: (sentence: Sentence) => string,
  { kind, nodes, problem, says }: Schemas.NodeIssueGroup,
) {
  const n = nodes.length
  const node = nodes[0]?.node ?? ""
  if (problem) return [t("node.wrong", n, node), t("node.facts", says.map(write))] as const
  switch (kind) {
    case "cordoned":
    case "maintenance":
    case "draining":
      return [
        t(`node.${kind}`, n, node),
        t("common.sentences", [t(`node.${kind}.why`), t(`node.${kind}.fix`)]),
      ] as const
    default:
      return [
        t("node.noRoom", n, node),
        t("common.sentences", [t("node.facts", says.map(write)), t("node.noRoom.fix")]),
      ] as const
  }
}

/** Components older than the tested version, one item for all of them. */
export function componentsBehind(
  capabilities: { items: { installations: Schemas.Installation[] }[] } | undefined,
  t: Translate,
): ClusterItem | undefined {
  const behind = (capabilities?.items.flatMap((c) => c.installations) ?? []).filter(
    (i) => i.upgrade === "behind-major" || i.upgrade === "behind-minor",
  )
  if (behind.length === 0) return undefined
  const builder = behind.some((i) => i.component === "zeabur-builder")
  return {
    key: "components-behind",
    health: "warn",
    text:
      behind.length === 1
        ? t(
            "cluster.attComponent",
            behind[0]?.displayName ?? "",
            behind[0]?.version ?? "",
            behind[0]?.tested ?? "",
          )
        : t("cluster.attComponents", behind.length),
    detail: t("common.sentences", [
      t(builder ? "cluster.attBuilder.why" : "cluster.attComponent.why"),
      t("cluster.attComponent.fix"),
    ]),
    members:
      behind.length > 1
        ? behind.map((i) => ({
            key: i.component,
            label: i.displayName,
            note: t("cluster.versionOf", i.version ?? "", i.tested ?? ""),
          }))
        : undefined,
    link: (
      <Link to="/cluster/components" className={buttonVariants({ variant: "outline", size: "sm" })}>
        {t("settings.components")}
      </Link>
    ),
  }
}

/** The server's node issue groups, one item each, without the problems of the servers that
 * `problems` names. The two lists are read at different times. */
export function nodeItems(
  t: Translate,
  write: (sentence: Sentence) => string,
  nodes?: Pick<Schemas.NodeList, "attention">,
  problems: readonly Pick<Schemas.ListedProblem, "nodes">[] = [],
): ClusterItem[] {
  const listed = new Set(problems.flatMap((p) => p.nodes?.map((node) => node.name) ?? []))
  return (nodes?.attention ?? [])
    .filter((group) => !group.problem || group.nodes.some((at) => !listed.has(at.node)))
    .map((group) => {
      const [text, detail] = nodeNotice(t, write, group)
      const names = group.nodes.map((at) => at.node)
      return {
        key: `node-${group.kind}-${names[0] ?? ""}`,
        health: group.health,
        text,
        detail,
        members: names.length > 1 ? names.map((name) => ({ key: name, label: name })) : undefined,
        link: <ServersLink names={names} />,
      }
    })
}

export function useAttention(): Attention {
  const attention = useClusterAttention()
  const update = useReleaseAttention()
  const items = update ? [update, ...attention.items] : attention.items
  return {
    ...attention,
    items: items.toSorted((a, b) => healthRank[a.health] - healthRank[b.health]),
  }
}

interface Read<T> {
  data: T | undefined
  error: Error | null
  isSuccess: boolean
}

/** The sources whose last read failed. A metrics source that is not
 * installed and components the person may not list have nothing to say. */
export function missingChecks(
  t: Translate,
  {
    problems,
    upgrades,
    nodes,
    capabilities,
  }: {
    problems: Read<Pick<Schemas.ProblemList, "errors">>
    upgrades: Read<Pick<Schemas.Upgrades, "errors">>
    nodes: Read<Pick<Schemas.NodeList, "errors" | "usageError" | "diskError">>
    capabilities: Read<unknown>
  },
): string[] {
  const missing: string[] = []
  function note(source: string, read: Read<unknown>, errors: Schemas.Status[] = []) {
    if (read.isSuccess && !errors.length) return
    const denied = isStatus(read.error, 403) || errors.some((e) => e.code === 403)
    missing.push(denied ? t("cluster.readDenied", source) : source)
  }
  note(t("cluster.whatProblems"), problems, problems.data?.errors)
  note(t("cluster.whatUpgrades"), upgrades, upgrades.data?.errors)
  note(t("cluster.whatNodes"), nodes, nodes.data?.errors)
  const metrics = [nodes.data?.usageError, nodes.data?.diskError].filter(
    (e): e is Schemas.Status => !!e && e.code !== 404,
  )
  if (metrics.length) note(t("cluster.whatUsage"), nodes, metrics)
  if (!isStatus(capabilities.error, 403)) note(t("cluster.whatComponents"), capabilities)
  return missing
}

function useClusterAttention(): Attention {
  const t = useT()
  const date = useDate()
  const write = useSentence()
  const upgradesRead = useQuery(upgradesQuery)
  const nodesRead = useQuery(nodesQuery)
  const capabilitiesRead = useQuery(capabilitiesQuery)
  const problemsRead = useQuery(clusterProblemsQuery)
  const upgrades = upgradesRead.data
  const listed = problemsRead.data?.items ?? []
  const items = [
    eolItem(t, date, upgrades),
    skewItem(t, upgrades),
    ...nodeItems(t, write, nodesRead.data, listed),
    componentsBehind(capabilitiesRead.data, t),
  ]
  const reads = [problemsRead, upgradesRead, nodesRead, capabilitiesRead]
  return {
    problems: listed.filter((problem) => !problem.project),
    items: items.filter((i) => i !== undefined),
    pending: reads.some((r) => r.isPending),
    missing: missingChecks(t, {
      problems: problemsRead,
      upgrades: upgradesRead,
      nodes: nodesRead,
      capabilities: capabilitiesRead,
    }),
    unreachable: reads.every((r) => r.isError && isUnreachable(r.error)),
  }
}
