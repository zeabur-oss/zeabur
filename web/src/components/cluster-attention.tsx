// What in the cluster someone has to act on, as an item, and the versions among it. The cluster page
// lists all items, and Home lists the versions.
import { useQuery } from "@tanstack/react-query"
import type { ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { isStatus, type Schemas } from "@/api/client"
import { upgradesQuery } from "@/api/queries/cluster"
import { Entry } from "@/components/section"
import { HOW, OutLink, UpgradeButton, useNewer } from "@/components/zeabur-version"
import { useT, type Translate } from "@/i18n"
import { useDate } from "@/lib/date"
import type { Health } from "@/model/service"
import type { Newer } from "@/model/update-check"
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

export function useReleaseAttention(): ClusterItem | undefined {
  const t = useT()
  const { zeabur, newer } = useNewer()
  return zeabur && newer ? updateItem(t, zeabur, newer) : undefined
}

/** One cluster item: what, what follows and the fix, and the nodes behind a disclosure when there
 * are several. */
export function AttentionEntry({ item }: { item: ClusterItem }) {
  const t = useT()
  return (
    <Entry health={item.health} title={item.text} action={item.link}>
      {item.detail ? <p className="text-pretty text-secondary">{item.detail}</p> : null}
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
                    <span className="shrink-0 text-secondary">{member.note}</span>
                  ) : null}
                </li>
              ))}
            </ul>
          </CollapsibleContent>
        </Collapsible>
      ) : null}
    </Entry>
  )
}
