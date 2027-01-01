// The API server's readiness checks (/readyz) and the scheduler's and controller manager's
// leader leases: one line when all is well, the failing checks named otherwise.
import { useQuery } from "@tanstack/react-query"
import CaretRightIcon from "~icons/ph/caret-right"

import { shownData, isStatus, isUnreachable, toProblem, type Schemas, isUnread } from "@/api/client"
import { clusterHealthQuery } from "@/api/queries/cluster"
import { Ago } from "@/components/bits"
import { Sheet } from "@/components/section"
import { Problem } from "@/components/problem"
import { Refused } from "@/components/refused"
import { StatusDot } from "@/components/status"
import { NotRead } from "@/components/unreachable"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { useT, type Translate } from "@/i18n"
import { Section } from "@/routes/cluster/section"

type ClusterHealth = Schemas.ClusterHealth

export const troubled = (health: ClusterHealth) =>
  health.failing.length > 0 || health.leaders.some((lease) => !lease.current)

/** The API server when it is fine: one row under the servers. */
export function ApiServerRow() {
  const t = useT()
  const health = shownData(useQuery(clusterHealthQuery))
  if (!health || troubled(health)) return null
  return (
    <Sheet>
      <Collapsible>
        <div className="flex items-center gap-3 px-5 py-3.5">
          <StatusDot health="ok" />
          <span className="text-sm font-medium text-main">{t("cluster.apiServer")}</span>
          <span className="type-meta text-secondary">{t("cluster.apiReady")}</span>
          <CollapsibleTrigger variant="disclosure" className="ml-auto">
            <CaretRightIcon aria-hidden="true" />
            {t("refused.details")}
            <span className="sr-only">{t("cluster.apiServer")}</span>
          </CollapsibleTrigger>
        </div>
        <CollapsibleContent>
          <div className="pl-5">
            <CoverageText health={health} />
          </div>
        </CollapsibleContent>
      </Collapsible>
    </Sheet>
  )
}

/** The API server when a check fails or cannot be read. */
export function HealthSection() {
  const t = useT()
  const health = useQuery(clusterHealthQuery)
  const data = shownData(health)
  if (health.isPending || (data && !troubled(data))) return null
  return (
    <Section id="cluster-api-server" title={t("cluster.apiServer")}>
      {isUnread(health) ? (
        isUnreachable(health.error) ? (
          <NotRead />
        ) : isStatus(health.error, 401) || isStatus(health.error, 403) ? (
          <Refused
            refusal={toProblem(health.error)}
            what={t("cluster.whatApiServer")}
            missing={["get /readyz"]}
          />
        ) : (
          <div className="flex flex-col gap-2">
            <p className="flex items-center gap-2 text-muted-foreground">
              <StatusDot health="idle" />
              {t("cluster.apiUnknown")}
            </p>
            <Problem error={health.error} />
          </div>
        )
      ) : (
        <Sheet>
          <div className="px-5 py-4">
            <Readiness health={health.data} />
          </div>
        </Sheet>
      )}
    </Section>
  )
}

export function leaseState(
  t: Translate,
  lease: Pick<Schemas.LeaderLease, "current" | "renewedAt">,
) {
  if (!lease.renewedAt) return t("cluster.leaseMissing")
  return t(lease.current ? "cluster.leaseRenewed" : "cluster.leaseStale")
}

function Readiness({ health }: { health: ClusterHealth }) {
  const t = useT()
  const stale = health.leaders.filter((lease) => !lease.current)
  const failing = health.failing.length
  return (
    <div className="flex flex-col gap-2">
      <p className="flex items-center gap-2">
        <StatusDot health={failing > 0 ? "fail" : stale.length > 0 ? "warn" : "ok"} />
        <span className={failing > 0 ? "font-medium" : undefined}>
          {failing > 0 ? t("cluster.apiFailing", failing) : t("cluster.apiReady")}
        </span>
      </p>
      {failing > 0 || stale.length > 0 ? (
        <ul className="flex flex-col">
          {health.failing.map((check) => (
            <li
              key={check.name}
              className="flex flex-wrap items-baseline gap-x-3 gap-y-0.5 border-t border-rule py-2 first:border-t-0"
            >
              <span className="type-mono" translate="no">
                {check.name}
              </span>
              <span className="type-meta text-muted-foreground" lang="en">
                {check.reason ?? t("cluster.apiCheckFailed")}
              </span>
            </li>
          ))}
          {stale.map((lease) => (
            <li
              key={lease.component}
              className="flex flex-wrap items-baseline gap-x-3 gap-y-0.5 border-t border-rule py-2 first:border-t-0"
            >
              <span className="type-mono" translate="no">
                {lease.component}
              </span>
              <span className="type-meta text-muted-foreground">
                {leaseState(t, lease)} {lease.renewedAt && <Ago iso={lease.renewedAt} />}
              </span>
            </li>
          ))}
        </ul>
      ) : null}
      <Coverage health={health} />
    </div>
  )
}

function Coverage({ health }: { health: ClusterHealth }) {
  const t = useT()
  return (
    <Collapsible>
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {t("refused.details")}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <CoverageText health={health} />
      </CollapsibleContent>
    </Collapsible>
  )
}

function CoverageText({ health }: { health: ClusterHealth }) {
  const t = useT()
  return (
    <div className="flex flex-col gap-2 pt-2 type-meta text-muted-foreground">
      <p>{t("cluster.apiCovers", health.checks)}</p>
      <p>{health.leaders.length > 0 ? t("cluster.apiLeases") : t("cluster.apiNotCovered")}</p>
      {health.leaders.length > 0 ? (
        <dl className="grid grid-cols-pairs gap-x-4 gap-y-1">
          {health.leaders.map((lease) => (
            <div key={lease.component} className="contents">
              <dt className="type-mono" translate="no">
                {lease.component}
              </dt>
              <dd>
                {leaseState(t, lease)} {lease.renewedAt && <Ago iso={lease.renewedAt} />}
              </dd>
            </div>
          ))}
        </dl>
      ) : null}
    </div>
  )
}
