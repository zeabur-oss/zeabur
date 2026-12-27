import { CardBody, Card } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"
import { FoldedRows } from "@/components/folded"
import { PageState } from "@/components/page-state"
import { useQuery } from "@tanstack/react-query"

import { shownData } from "@/api/client"
import { clusterAlertsQuery, clusterGapsQuery, clusterHealthQuery } from "@/api/queries"
import { AlertList, RecentNote } from "@/components/alerts"
import { UnreadKinds, Unusable } from "@/components/refused"
import { hasNews } from "@/model/alerts"
import { ClusterGaps } from "@/components/gaps"
import { useT } from "@/i18n"
import { ClusterProblem } from "@/components/cluster-problem"
import { ClusterFrame } from "@/routes/cluster/frame"
import { AttentionEntry, useAttention } from "@/routes/cluster/attention"
import { HealthSection, troubled } from "@/routes/cluster/health"
import { UsageSection } from "@/routes/cluster/usage"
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
    <div id="cluster-alerts" className="scroll-mt-6">
      <Section id="cluster-alerts-title" title={t("alerts.nodes")} count={data.items.length}>
        <div className="flex flex-col gap-2">
          <Card>
            <AlertList alerts={data.items} limit={ALERTS_SHOWN} />
          </Card>
          <RecentNote />
          <Unusable errors={data.errors} />
        </div>
      </Section>
    </div>
  )
}

function Suggestions() {
  const t = useT()
  const gaps = useQuery(clusterGapsQuery)
  const items = gaps.data?.items ?? []
  const errors = gaps.data?.errors ?? []
  if (!items.length && !errors.length) return null
  return (
    <div id="cluster-gaps" className="scroll-mt-6">
      <Section id="cluster-gaps-title" title={t("suggestions.title")}>
        <UnreadKinds errors={errors} />
        {items.length > 0 ? (
          <Card>
            <ClusterGaps gaps={items} />
          </Card>
        ) : null}
      </Section>
    </div>
  )
}

const ATTENTION_SHOWN = 5

/** The cluster's own problems, then its maintenance. */
function useRows() {
  const { problems, items, checked, pending, ...read } = useAttention()
  const gaps = useQuery(clusterGapsQuery)
  const health = useQuery(clusterHealthQuery)
  const data = shownData(health)
  return {
    ...read,
    pending: pending || gaps.isPending || health.isPending,
    troubled: data && troubled(data),
    checked: checked && health.isSuccess && gaps.isSuccess && gaps.data.errors.length === 0,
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
    <div id="cluster-attention" className="scroll-mt-6">
      <Section id="cluster-attention-title" title={t("attention.title")} count={rows.length}>
        <Card>
          <FoldedRows items={rows} limit={ATTENTION_SHOWN} keyOf={(row) => row.key}>
            {(row) =>
              "item" in row ? (
                <AttentionEntry item={row.item} />
              ) : (
                <li>
                  <ClusterProblem problem={row.problem} on="cluster" />
                </li>
              )
            }
          </FoldedRows>
          {checked ? null : (
            <CardBody>
              <p className="type-meta text-secondary">{t("cluster.partlyChecked")}</p>
            </CardBody>
          )}
        </Card>
      </Section>
    </div>
  )
}
