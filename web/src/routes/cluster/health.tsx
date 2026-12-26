// The API server's readiness checks (/readyz) and the scheduler's and controller manager's
// leader leases: one line when all is well, the failing checks named otherwise.
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Fact, Facts } from "@zeabur-oss/design-system/components/facts"
import { CardBody, Card } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"
import { useQuery } from "@tanstack/react-query"

import { shownData, isStatus, isUnreachable, toProblem, type Schemas, isUnread } from "@/api/client"
import { clusterHealthQuery } from "@/api/queries"
import { Ago } from "@/components/bits"
import { Problem } from "@/components/problem"
import { Refused } from "@/components/refused"
import { StatusDot } from "@/components/status"
import { NotRead } from "@/components/unreachable"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { useT } from "@/i18n"

type ClusterHealth = Schemas.ClusterHealth

export const troubled = (health: ClusterHealth) =>
  health.failing.length > 0 || health.leaders.some((lease) => !lease.current)

/** The API server when it is fine: one row under the servers. */
export function ApiServerRow() {
  const t = useT()
  const health = shownData(useQuery(clusterHealthQuery))
  if (!health || troubled(health)) return null
  return (
    <Card>
      <Collapsible>
        <ListRow
          as="div"
          leading={<StatusDot health="ok" />}
          title={
            <span className="flex flex-wrap items-baseline gap-x-3">
              {t("cluster.apiServer")}
              <span className="font-normal text-secondary">{t("cluster.apiReady")}</span>
            </span>
          }
          actions={
            <CollapsibleTrigger variant="disclosure" className="ml-auto">
              {t("refused.details")}
              <span className="sr-only">{t("cluster.apiServer")}</span>
            </CollapsibleTrigger>
          }
        />
        <CollapsibleContent>
          <CardBody>
            <CoverageText health={health} />
          </CardBody>
        </CollapsibleContent>
      </Collapsible>
    </Card>
  )
}

/** The API server when a check fails or cannot be read. */
export function HealthSection() {
  const t = useT()
  const health = useQuery(clusterHealthQuery)
  const data = shownData(health)
  if (health.isPending || (data && !troubled(data))) return null
  return (
    <div id="cluster-api-server" className="scroll-mt-6">
      <Section id="cluster-api-server-title" title={t("cluster.apiServer")}>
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
              <p className="flex items-center gap-2 text-secondary">
                <StatusDot health="idle" />
                {t("cluster.apiUnknown")}
              </p>
              <Problem error={health.error} />
            </div>
          )
        ) : (
          <Card>
            <Readiness health={health.data} />
          </Card>
        )}
      </Section>
    </div>
  )
}

function Readiness({ health }: { health: ClusterHealth }) {
  const t = useT()
  const stale = health.leaders.filter((lease) => !lease.current)
  const failing = health.failing.length
  return (
    <>
      <ListRow
        as="div"
        leading={<StatusDot health={failing > 0 ? "fail" : stale.length > 0 ? "warn" : "ok"} />}
        title={failing > 0 ? t("cluster.apiFailing", failing) : t("cluster.apiReady")}
      />
      {failing > 0 || stale.length > 0 ? (
        <ul className="flex flex-col">
          {health.failing.map((check) => (
            <ListRow
              key={check.name}
              title={
                <span className="type-mono" translate="no">
                  {check.name}
                </span>
              }
              description={
                <span className="type-meta text-secondary" lang="en">
                  {check.reason ?? t("cluster.apiCheckFailed")}
                </span>
              }
            />
          ))}
          {stale.map((lease) => (
            <ListRow
              key={lease.component}
              title={
                <span className="type-mono" translate="no">
                  {lease.component}
                </span>
              }
              description={
                <span className="type-meta text-secondary">
                  {t("cluster.leaseStale")} <Ago iso={lease.renewedAt} />
                </span>
              }
            />
          ))}
        </ul>
      ) : null}
      <Coverage health={health} />
    </>
  )
}

function Coverage({ health }: { health: ClusterHealth }) {
  const t = useT()
  return (
    <Collapsible>
      <CollapsibleTrigger variant="row">{t("refused.details")}</CollapsibleTrigger>
      <CollapsibleContent>
        <CardBody>
          <CoverageText health={health} />
        </CardBody>
      </CollapsibleContent>
    </Collapsible>
  )
}

function CoverageText({ health }: { health: ClusterHealth }) {
  const t = useT()
  return (
    <div className="flex flex-col gap-2 pt-2 type-meta text-secondary">
      <p>{t("cluster.apiCovers", health.checks)}</p>
      <p>{health.leaders.length > 0 ? t("cluster.apiLeases") : t("cluster.apiNotCovered")}</p>
      {health.leaders.length > 0 ? (
        <Facts>
          {health.leaders.map((lease) => (
            <Fact
              key={lease.component}
              label={
                <span translate="no" className="type-mono">
                  {lease.component}
                </span>
              }
            >
              {lease.current ? t("cluster.leaseRenewed") : t("cluster.leaseStale")}{" "}
              <Ago iso={lease.renewedAt} />
            </Fact>
          ))}
        </Facts>
      ) : null}
    </div>
  )
}
