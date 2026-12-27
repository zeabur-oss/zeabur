import { useQuery } from "@tanstack/react-query"

import { shownData } from "@/api/client"
import { clusterAlertsQuery, clusterGapsQuery, clusterHealthQuery } from "@/api/queries"
import { useStaleSince } from "@/api/stale"
import { AlertList, RecentNote } from "@/components/alerts"
import { UnreadKinds, Unusable } from "@/components/refused"
import { hasNews } from "@/model/alerts"
import { ClusterGaps } from "@/components/gaps"
import { FoldedRows, PageState, Sheet } from "@/components/section"
import { useT } from "@/i18n"
import { ClusterProblem } from "@/components/cluster-problem"
import { ClusterFrame } from "@/routes/cluster/frame"
import { AttentionEntry, useAttention } from "@/routes/cluster/attention"
import { HealthSection, troubled } from "@/routes/cluster/health"
import { UsageSection } from "@/routes/cluster/usage"
import { Section } from "@/routes/cluster/section"
import { RemovedServer } from "@/routes/cluster/server-remove"
import { ServersSection } from "@/routes/cluster/servers"

export function ClusterPage() {
  return (
    <ClusterFrame tab="overview">
      <Attention />
      <Suggestions />
      <HealthSection />
      <ServersSection />
      <UsageSection />
      <NodeAlerts />
      <RemovedServer />
    </ClusterFrame>
  )
}

const ALERTS_SHOWN = 20

/** Falco's alerts about no namespace: a node's own processes. Shown only when there are some. */
function NodeAlerts() {
  const t = useT()
  const data = useQuery(clusterAlertsQuery).data
  if (!data || data.error || !hasNews(data)) return null
  return (
    <Section id="cluster-alerts" title={t("alerts.nodes")} count={data.items.length}>
      <div className="flex flex-col gap-2">
        <AlertList alerts={data.items} limit={ALERTS_SHOWN} />
        <RecentNote />
        <Unusable errors={data.errors} />
      </div>
    </Section>
  )
}

function Suggestions() {
  const t = useT()
  const gaps = useQuery(clusterGapsQuery)
  const items = gaps.data?.items ?? []
  const errors = gaps.data?.errors ?? []
  if (!items.length && !errors.length) return null
  return (
    <Section id="cluster-gaps" title={t("suggestions.title")}>
      <UnreadKinds errors={errors} />
      {items.length > 0 ? (
        <Sheet>
          <ClusterGaps gaps={items} />
        </Sheet>
      ) : null}
    </Section>
  )
}

const ATTENTION_SHOWN = 5

/** The cluster's own problems, then its maintenance. */
function useRows() {
  const { problems, items, checked, pending, ...read } = useAttention()
  const gaps = useQuery(clusterGapsQuery)
  const health = useQuery(clusterHealthQuery)
  const data = shownData(health)
  const stale = useStaleSince()
  return {
    ...read,
    pending: pending || gaps.isPending || health.isPending,
    troubled: data && troubled(data),
    checked:
      !stale && checked && health.isSuccess && gaps.isSuccess && gaps.data.errors.length === 0,
    rows: [
      ...problems.map((problem) => ({
        key: problem.id,
        health: problem.diagnosis.severity,
        problem,
      })),
      ...items.map((item) => ({ key: item.key, health: item.health, item })),
    ],
  }
}

/** What to say while nothing is listed. */
const quietWords = (checked: boolean, unreachable: boolean) => {
  if (checked) return "cluster.allClear"
  return unreachable ? "cluster.cannotCheck" : "cluster.notChecked"
}

function Attention() {
  const t = useT()
  const { rows, pending, checked, unreachable, troubled } = useRows()
  if (pending || (rows.length === 0 && troubled)) return null
  if (rows.length === 0)
    return (
      <PageState health={checked ? "ok" : "idle"} sentence={t(quietWords(checked, unreachable))} />
    )
  return (
    <Section id="cluster-attention" title={t("attention.title")} count={rows.length}>
      <Sheet>
        <FoldedRows items={rows} limit={ATTENTION_SHOWN} keyOf={(row) => row.key}>
          {(row) =>
            "item" in row ? (
              <AttentionEntry item={row.item} />
            ) : (
              <ClusterProblem problem={row.problem} on="cluster" />
            )
          }
        </FoldedRows>
        {checked ? null : (
          <p className="px-5 py-3 type-meta text-secondary">{t("cluster.partlyChecked")}</p>
        )}
      </Sheet>
    </Section>
  )
}
