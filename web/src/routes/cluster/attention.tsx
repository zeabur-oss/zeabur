// What in the cluster needs someone: end of support, version skew, nodes down, full or under
// pressure, components behind. Each item says what happens because of it and what to do; the same
// outcome on many nodes is one item. The cluster page lists them, and Home lifts the ones that take
// services down.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { isStatus, isUnreachable, type Schemas } from "@/api/client"
import { capabilitiesQuery, nodesQuery, upgradesQuery } from "@/api/queries"
import { StatusDot } from "@/components/status"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { useT } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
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
  /** The nodes it is about. */
  nodes: string[]
  /** It takes services down, or is about to; else it only limits what comes next. */
  problem: boolean
  /** Home lists it although it takes nothing down, because someone has to act. */
  lift?: boolean
}

export interface Attention {
  items: ClusterItem[]
  pending: boolean
  updatePending: boolean
  /** Every read the list comes from answered (the components' refusal counts as an answer). */
  checked: boolean
  /** No read got an answer because the cluster does not answer. */
  unreachable: boolean
}

/** A node issue group's sentence: what, then what follows and the next step. */
export function useIssueText() {
  const t = useT()
  const { percent } = useQuantityFormat()
  return (group: Schemas.NodeIssueGroup): { text: string; detail: string } => {
    const first = group.issues[0]
    const n = group.issues.length
    const node = first?.node ?? ""
    const share = first?.share != null ? percent(first.share) : ""
    const severe = group.health === "fail"
    switch (group.kind) {
      case "memoryFull":
        return {
          text: t("node.memoryFull", n, node, share),
          detail: t("common.sentences", [
            severe ? t("node.memoryFull.fail") : t("node.memoryFull.warn"),
            t("node.memoryFull.fix"),
          ]),
        }
      case "diskFull":
        return {
          text: t("node.diskFull", n, node, share),
          detail: t("common.sentences", [
            severe ? t("node.diskFull.fail") : t("node.diskFull.warn"),
            t("node.diskFull.fix"),
          ]),
        }
      case "cordoned":
        return {
          text: t("node.cordoned", n, node),
          detail: t("common.sentences", [t("node.cordoned.why"), t("node.cordoned.fix", n, node)]),
        }
      case "reservedMemory":
      case "reservedCpu":
        return {
          text: t(`node.${group.kind}`, n, node, share),
          detail: t("common.sentences", [t(`node.${group.kind}.why`), t(`node.${group.kind}.fix`)]),
        }
      default:
        return {
          text: t(`node.${group.kind}`, n, node),
          detail: t("common.sentences", [t(`node.${group.kind}.why`), t(`node.${group.kind}.fix`)]),
        }
    }
  }
}

/** A newer Zeabur release: how to upgrade the way it was installed, and for a security
 * release the versions that fix the running one. */
type Translate = ReturnType<typeof useT>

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
    nodes: [],
    problem: false,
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
      <Link to="/cluster/components" className={buttonVariants({ variant: "outline", size: "sm" })}>
        {t("settings.components")}
      </Link>
    ),
    nodes: [],
    problem: false,
  }
}

/** End of support, as the server found it: past, or coming while only patches still ship. */
export function eolItem(
  t: Translate,
  date: (date: string) => string,
  upgrades?: Pick<Schemas.Upgrades, "minor" | "attention"> & {
    release?: Pick<Schemas.Release, "endOfLifeAt"> | null
  },
): ClusterItem | undefined {
  const minor = upgrades?.minor ?? ""
  const eol = upgrades?.release?.endOfLifeAt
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
    nodes: [],
    problem: false,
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
    nodes: skewed.map((s) => s.node),
    problem: false,
  }
}

/** The server's node issue groups, one item each. */
function nodeItems(
  t: Translate,
  percent: (share: number) => string,
  issueText: ReturnType<typeof useIssueText>,
  nodes?: Schemas.NodeList,
): ClusterItem[] {
  const items: ClusterItem[] = []
  const nodesLink = (
    <Link
      to="/cluster"
      hash="cluster-nodes"
      className={buttonVariants({ variant: "outline", size: "sm" })}
    >
      {t("cluster.nodes")}
    </Link>
  )
  for (const group of nodes?.attention ?? []) {
    const { text, detail } = issueText(group)
    items.push({
      key: `node-${group.kind}`,
      health: group.health,
      text,
      detail,
      members:
        group.issues.length > 1
          ? group.issues.map((i) => ({
              key: i.node,
              label: i.node,
              note: i.share != null ? percent(i.share) : undefined,
            }))
          : undefined,
      link: nodesLink,
      nodes: group.issues.map((i) => i.node),
      problem: group.problem,
    })
  }
  return items
}

export function useAttention(): Attention {
  const t = useT()
  const date = useDate()
  const { percent } = useQuantityFormat()
  const issueText = useIssueText()
  const upgradesRead = useQuery(upgradesQuery)
  const nodesRead = useQuery(nodesQuery)
  const capabilitiesRead = useQuery(capabilitiesQuery)
  const upgrades = upgradesRead.data
  const nodes = nodesRead.data
  const capabilities = capabilitiesRead.data
  const { zeabur, newer, pending: updatePending } = useNewer()
  const update = zeabur && newer ? updateItem(t, zeabur, newer) : undefined
  const items = [
    ...[eolItem(t, date, upgrades), skewItem(t, upgrades)].filter((i) => i !== undefined),
    ...nodeItems(t, percent, issueText, nodes),
  ]
  const behind = componentsBehind(capabilities, t)
  if (behind) items.push(behind)
  if (update) items.unshift(update)
  const answered = (read: { isSuccess: boolean }) => read.isSuccess
  const reads = [upgradesRead, nodesRead, capabilitiesRead]
  return {
    items: items.toSorted((a, b) => healthRank[a.health] - healthRank[b.health]),
    pending: reads.some((r) => r.isPending),
    updatePending,
    checked:
      answered(upgradesRead) &&
      answered(nodesRead) &&
      (answered(capabilitiesRead) || isStatus(capabilitiesRead.error, 403)),
    unreachable: reads.every((r) => r.isError && isUnreachable(r.error)),
  }
}

/** One cluster item: its dot, what, what follows and the fix, and the nodes behind a
 * disclosure when there are several. */
export function AttentionRow({ item, inset = false }: { item: ClusterItem; inset?: boolean }) {
  const t = useT()
  return (
    <li
      className={
        inset
          ? "flex items-start gap-x-4 border-t border-rule px-4 py-3 first:border-t-0"
          : "flex items-start gap-x-3 border-t border-rule py-2.5 first:border-t-0"
      }
    >
      {inset ? (
        <span className="flex h-5 w-4 shrink-0 items-center justify-center">
          <StatusDot health={item.health} />
        </span>
      ) : (
        <StatusDot health={item.health} className="mt-1.5 shrink-0" />
      )}
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="min-w-0 font-medium break-words">{item.text}</span>
        {item.detail ? (
          <span className="type-meta text-muted-foreground">{item.detail}</span>
        ) : null}
        {item.members ? (
          <Collapsible>
            <CollapsibleTrigger variant="disclosure">
              <CaretRightIcon aria-hidden="true" />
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
                      <span className="shrink-0 text-muted-foreground">{member.note}</span>
                    ) : null}
                  </li>
                ))}
              </ul>
            </CollapsibleContent>
          </Collapsible>
        ) : null}
      </div>
      {item.link ? <span className="flex shrink-0 self-center">{item.link}</span> : null}
    </li>
  )
}
