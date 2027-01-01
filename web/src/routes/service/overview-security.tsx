// Security on Overview: one row for each kind of finding, and nothing when there is none.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import BugIcon from "~icons/ph/bug-beetle"
import CaretRightIcon from "~icons/ph/caret-right"
import KeyIcon from "~icons/ph/key"
import ShieldCheckIcon from "~icons/ph/shield-check"
import TerminalWindowIcon from "~icons/ph/terminal-window"

import type { Schemas } from "@/api/client"
import { projectAttacksQuery } from "@/api/queries/security"
import { More } from "@/components/bits"
import { Behavior } from "@/components/findings"
import { OverviewPart } from "@/components/overview-card"
import { useI18n, useT } from "@/i18n"
import { formatAgo, formatDayTime } from "@/lib/format"
import type { Icon } from "@/lib/icon"
import { isRefused } from "@/lib/status"
import { cn } from "@/lib/utils"
import type { Alert } from "@/model/alerts"
import { attackReason } from "@/model/crowdsec"
import { behaviorHealth, sourceState, worstAlert } from "@/model/findings"
import { sitesOf, type Health, type Network, type Service } from "@/model/service"
import { countsOf, severityHealth, severityIn, worstOf } from "@/model/vulnerabilities"
import type { ServicePlace } from "@/lib/page-places"
import { useFindings } from "@/routes/service/findings"

export function ServiceSecurity({
  project,
  service,
  network,
  loaded,
  onTab,
}: {
  project: string
  service: Service
  network: Network
  /** The numbers above it have their height. */
  loaded: boolean
  onTab: (place: ServicePlace) => void
}) {
  const t = useT()
  const { scan, runtime, alerts } = useFindings(project, service)
  const attacked = useAttacked(project, service, network, loaded)
  const view = <More onClick={() => onTab("findings")}>{t("common.view")}</More>
  const worst = worstAlert(alerts.filter((alert) => alert.recent))
  const { secrets = [], vulnerabilities = [] } = scan.data ?? {}
  const serious = vulnerabilities.filter((found) =>
    ["critical", "high"].includes(severityIn(found)),
  )
  const worstSecret = worstOf(countsOf(secrets))
  const unread = [scan.data, runtime.data].some(
    (data) => sourceState(data) === "unread" && !isRefused(data?.error),
  )
  // It would move when the numbers above get their height.
  if (!loaded) return null
  if (!worst && !attacked && secrets.length + serious.length === 0 && !unread) return null
  return (
    <OverviewPart id="security" title={t("findings.title")}>
      <ul className="divide-y divide-main">
        {worst ? (
          <Did alert={worst} others={alerts.filter((a) => a.recent).length - 1} action={view} />
        ) : null}
        {worstSecret ? (
          <Row
            icon={KeyIcon}
            health={severityHealth[worstSecret]}
            title={t("vuln.secretCount", secrets.length)}
            action={view}
          >
            {t("findings.first.secrets.next")}
          </Row>
        ) : null}
        {serious.length > 0 ? <Vulnerable serious={serious} action={view} /> : null}
        {unread ? <Row icon={ShieldCheckIcon} title={t("findings.unread")} action={view} /> : null}
        {attacked ? <Attacked {...attacked} /> : null}
      </ul>
    </OverviewPart>
  )
}

const tones: Partial<Record<Health, string>> = {
  fail: "text-fail-strong",
  warn: "text-warn-strong",
}

function Row({
  icon: RowIcon,
  health = "idle",
  title,
  action,
  children,
}: {
  icon: Icon
  health?: Health
  title: ReactNode
  action: ReactNode
  children?: ReactNode
}) {
  return (
    <li className="flex min-w-0 items-center gap-3 px-5 py-3">
      <RowIcon
        aria-hidden="true"
        className={cn("size-4 shrink-0", tones[health] ?? "text-secondary")}
      />
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="text-sm font-medium wrap-anywhere text-main">{title}</span>
        {children ? <span className="text-xs text-secondary">{children}</span> : null}
      </span>
      {action}
    </li>
  )
}

/** The worst of what it did in the last 7 days. */
function Did({ alert, others, action }: { alert: Alert; others: number; action: ReactNode }) {
  const { t, locale } = useI18n()
  return (
    <Row
      icon={TerminalWindowIcon}
      health={behaviorHealth(alert.severity)}
      title={<Behavior rule={alert.rule} />}
      action={action}
    >
      {t("common.sentences", [
        alert.happenedAt
          ? t("findings.happened", formatAgo(alert.happenedAt, locale), alert.count)
          : undefined,
        others > 0 ? t("findings.others", others) : undefined,
        t("findings.first.behavior.next"),
      ])}
    </Row>
  )
}

/** The critical and high vulnerabilities, those that can be fixed first. */
function Vulnerable({
  serious,
  action,
}: {
  serious: Schemas.TrivyVulnerability[]
  action: ReactNode
}) {
  const t = useT()
  const fixable = serious.filter((found) => found.fixedVersion)
  const counts = countsOf(fixable.length > 0 ? fixable : serious)
  const words = (["critical", "high"] as const)
    .filter((severity) => counts[severity] > 0)
    .map((severity) => t(`findings.vulnerabilities.${severity}`, counts[severity]))
  const list = t("common.list", words)
  const rest = serious.length - fixable.length
  return (
    <Row
      icon={BugIcon}
      health={counts.critical > 0 ? "fail" : "warn"}
      title={fixable.length > 0 ? t("findings.canFix", list) : list}
      action={action}
    >
      {fixable.length > 0
        ? t("common.sentences", [
            t("findings.first.fix.next"),
            rest > 0 ? t("findings.notFixable", rest) : undefined,
          ])
        : t("findings.first.noFix")}
    </Row>
  )
}

/** The most attacked of the service's domains. A person who may not read the attacks, and a
 * cluster without CrowdSec, have none. */
function useAttacked(project: string, service: Service, network: Network, loaded: boolean) {
  const hosts = new Set(sitesOf(network, service).map(({ host }) => host))
  const { data } = useQuery({
    ...projectAttacksQuery(project),
    enabled: loaded && hosts.size > 0,
  })
  const [most] = (data?.hosts ?? [])
    .filter(({ host, blocked, recorded }) => hosts.has(host) && blocked + recorded > 0)
    .toSorted((a, b) => b.blocked - a.blocked || b.recorded - a.recorded)
  return most && { most, since: data?.since }
}

function Attacked({
  most: { host, blocked, recorded, latest },
  since,
}: {
  most: Schemas.AttackedHost
  since?: string | null
}) {
  const { t, locale } = useI18n()
  const reason = attackReason(latest.scenario)
  const why = reason ? t(`crowdsec.reason.${reason}`) : latest.scenario
  return (
    <Row
      icon={ShieldCheckIcon}
      title={
        blocked > 0
          ? t("crowdsec.hostBlocked", blocked, host)
          : t("crowdsec.hostRecorded", recorded, host)
      }
      action={
        <Link
          to="/cluster/security"
          className="flex shrink-0 items-center gap-0.5 rounded text-xs font-medium text-secondary hover:text-main"
        >
          {t("common.view")}
          <CaretRightIcon className="size-3.5" aria-hidden="true" />
        </Link>
      }
    >
      {t("common.sentences", [
        t("crowdsec.latestOf", formatAgo(latest.at, locale), why),
        since ? t("crowdsec.countedSince", formatDayTime(since, locale)) : undefined,
      ])}
    </Row>
  )
}
