// What in the cluster calls for maintenance although nothing is broken: end of support, version
// skew, nodes that take no new replicas, components behind. Each item says what happens because of
// it and what to do; the same outcome on many nodes is one item. The cluster page lists them under
// the problems, and Home counts them.
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { StatusDot } from "@/components/status"
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"

import { isStatus, isUnreachable, type Schemas } from "@/api/client"
import { capabilitiesQuery, clusterProblemsQuery, nodesQuery, upgradesQuery } from "@/api/queries"
import { ServersLink } from "@/components/cluster-problem"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { useSentence, useT, type Sentence, type Translate } from "@/i18n"
import { healthRank, type Health } from "@/model/service"
import { useDate } from "@/routes/cluster/upgrade"
import type { Newer } from "@/model/update-check"
import { HOW, OutLink, UpgradeButton, useNewer } from "@/routes/cluster/zeabur-version"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"

export interface ClusterItem {
  key: string
  health: Health
  text: string
  /** What follows from it and what to do. */
  detail?: string
  /** The nodes or components it covers when there are several, behind a disclosure. */
  members?: { key: string; label: string; note?: string }[]
  link?: ReactNode
  /** Home lists it although nothing is broken, because someone has to act. */
  lift?: boolean
}

export interface Attention {
  /** The cluster's own problems, those of no project. */
  problems: Schemas.ListedProblem[]
  items: ClusterItem[]
  pending: boolean
  /** The last read of every source worked. */
  checked: boolean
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

function UpdateLinks({ zeabur, newer }: { zeabur: Schemas.ZeaburVersion; newer: Newer }) {
  const t = useT()
  return (
    <span className="flex flex-col items-end gap-2 sm:flex-row sm:items-center sm:gap-3">
      {newer.security.length > 0 ? (
        newer.security.map((release) => (
          <OutLink key={release.version} href={release.url}>
            {t("update.notesOf", release.version)}
          </OutLink>
        ))
      ) : (
        <OutLink href={newer.latest.url}>{t("update.notes")}</OutLink>
      )}
      <UpgradeButton zeabur={zeabur} newer={newer} />
    </span>
  )
}

/** A newer Zeabur release: how to upgrade the way it was installed, and for a security
 * release the versions that fix the running one. */
export function updateItem(t: Translate, zeabur: Schemas.ZeaburVersion, newer: Newer): ClusterItem {
  const by = zeabur.installedBy ?? undefined
  const local = by === "zeaburctl"
  const product = local ? "zeaburctl" : "Zeabur"
  const security = newer.security.length > 0
  return {
    key: "zeabur-update",
    health: newer.health,
    text: security
      ? t("update.security", product, zeabur.version)
      : t("update.out", product, newer.latest.version),
    detail: t("common.sentences", [
      security
        ? t("update.fixedIn", newer.security.map((r) => `v${r.version}`).join(t("common.sep")))
        : undefined,
      by ? t(HOW[by]) : undefined,
    ]),
    link: <UpdateLinks zeabur={zeabur} newer={newer} />,
    lift: security,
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
    detail: t("common.sentences", [t("cluster.attComponent.why"), t("cluster.attComponent.fix")]),
    members:
      behind.length > 1
        ? behind.map((i) => ({
            key: i.component,
            label: i.displayName,
            note: t("cluster.versionOf", i.version ?? "", i.tested ?? ""),
          }))
        : undefined,
    link: (
      <Link to="/cluster/components" className={buttonVariants({ variant: "secondary" })}>
        {t("settings.components")}
      </Link>
    ),
  }
}

/** End of support, as the server found it: past, or coming while only patches still ship. */
export function eolItem(
  t: Translate,
  date: (date: string) => string,
  upgrades?: Pick<Schemas.Upgrades, "minor" | "attention"> & {
    release?: Pick<Schemas.Release, "endOfLifeOn"> | null
  },
): ClusterItem | undefined {
  const minor = upgrades?.minor ?? ""
  const eol = upgrades?.release?.endOfLifeOn
  const finding = upgrades?.attention.find(
    (f) => f.state === "end-of-life" || (f.state === "maintenance" && eol),
  )
  if (!finding) return undefined
  const past = finding.state === "end-of-life"
  return {
    key: "eol",
    health: finding.health,
    text: past
      ? eol
        ? t("cluster.attEolPast", minor, date(eol))
        : t("cluster.attEolOld", minor)
      : t("cluster.attEolSoon", minor, date(eol ?? "")),
    detail: t("common.sentences", [
      past ? t("cluster.attEol.why") : t("cluster.attEolSoon.why"),
      t("cluster.attEol.fix"),
    ]),
    lift: past,
  }
}

/** Nodes whose kubelet is further behind the control plane than Kubernetes supports. */
export function skewItem(
  t: Translate,
  upgrades?: Pick<Schemas.Upgrades, "skew">,
): ClusterItem | undefined {
  const skewed = (upgrades?.skew ?? []).filter((s) => s.unsupported)
  if (skewed.length === 0) return undefined
  return {
    key: "skew",
    health: "fail",
    text:
      skewed.length === 1
        ? t("cluster.attSkew", skewed[0]?.node ?? "", skewed[0]?.kubeletVersion ?? "")
        : t("cluster.attSkewMany", skewed.length),
    detail: t("common.sentences", [t("cluster.attSkew.why"), t("cluster.attSkew.fix")]),
    members:
      skewed.length > 1
        ? skewed.map((s) => ({ key: s.node, label: s.node, note: s.kubeletVersion }))
        : undefined,
    lift: true,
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

/** The versions a person has to act on now: Zeabur's with a security fix, and Kubernetes' without
 * support. */
export function useUrgentVersions() {
  const t = useT()
  const date = useDate()
  const update = useReleaseAttention()
  const upgrades = useQuery(upgradesQuery)
  return {
    items: [update, eolItem(t, date, upgrades.data), skewItem(t, upgrades.data)]
      .filter((item) => item !== undefined)
      .filter((item) => item.lift),
    pending: upgrades.isPending,
    failed: upgrades.isError && !isStatus(upgrades.error, 403),
  }
}

function useReleaseAttention(): ClusterItem | undefined {
  const t = useT()
  const { zeabur, newer } = useNewer()
  return zeabur && newer ? updateItem(t, zeabur, newer) : undefined
}

interface Read<T> {
  data: T | undefined
  error: Error | null
  isSuccess: boolean
}

/** Whether the last read of each source worked and read all of it. A metrics source that is not
 * installed and components the person may not list have nothing to say. */
export function allChecked({
  problems,
  upgrades,
  nodes,
  capabilities,
}: {
  problems: Read<Pick<Schemas.ProblemList, "errors">>
  upgrades: Read<Pick<Schemas.Upgrades, "errors">>
  nodes: Read<Pick<Schemas.NodeList, "errors" | "usageError" | "diskError">>
  capabilities: Read<unknown>
}): boolean {
  const whole = [problems, upgrades, nodes].every(
    (read) => read.isSuccess && read.data?.errors.length === 0,
  )
  const measured = [nodes.data?.usageError, nodes.data?.diskError].every(
    (error) => !error || error.code === 404,
  )
  return whole && measured && (capabilities.isSuccess || isStatus(capabilities.error, 403))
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
    checked: allChecked({
      problems: problemsRead,
      upgrades: upgradesRead,
      nodes: nodesRead,
      capabilities: capabilitiesRead,
    }),
    unreachable: reads.every((r) => r.isError && isUnreachable(r.error)),
  }
}

/** One cluster item: what, what follows and the fix, and the nodes behind a disclosure when there
 * are several. */
export function AttentionEntry({ item }: { item: ClusterItem }) {
  const t = useT()
  return (
    <ListRow
      leading={<StatusDot health={item.health} />}
      title={item.text}
      actions={item.link}
      description={
        <div className="flex flex-col gap-0.5">
          {item.detail ? <p className="text-pretty text-secondary">{item.detail}</p> : null}
          {item.members ? (
            <Collapsible>
              <CollapsibleTrigger variant="disclosure">
                {t("cluster.showMembers", item.members.length)}
              </CollapsibleTrigger>
              <CollapsibleContent>
                <ul className="mt-1 flex max-h-60 flex-col overflow-y-auto type-meta">
                  {item.members.map((member) => (
                    <li key={member.key} className="flex min-w-0 items-baseline gap-2 py-0.5">
                      <span className="min-w-0 truncate" translate="no" title={member.label}>
                        {member.label}
                      </span>
                      {member.note ? (
                        <span className="shrink-0 text-secondary">{member.note}</span>
                      ) : null}
                    </li>
                  ))}
                </ul>
              </CollapsibleContent>
            </Collapsible>
          ) : null}
        </div>
      }
    />
  )
}
