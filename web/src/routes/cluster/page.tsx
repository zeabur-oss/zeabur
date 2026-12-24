import { useQuery } from "@tanstack/react-query"

import { clusterAlertsQuery, clusterGapsQuery, clusterProblemsQuery } from "@/api/queries"
import { AlertList, RecentNote } from "@/components/alerts"
import { Unusable } from "@/components/refused"
import { folded, hasNews } from "@/model/alerts"
import { GapList } from "@/components/gaps"
import { FoldedRows, PageState, Sheet } from "@/components/section"
import { useT } from "@/i18n"
import { worstOf } from "@/model/severity"
import { ClusterProblem } from "@/components/cluster-problem"
import { ClusterFrame } from "@/routes/cluster/frame"
import { AttentionEntry, useAttention } from "@/routes/cluster/attention"
import { HealthSection } from "@/routes/cluster/health"
import { NodesSection } from "@/routes/cluster/nodes"
import { UsageSection } from "@/routes/cluster/usage"
import { Section } from "@/routes/cluster/section"

export function ClusterPage() {
  return (
    <ClusterFrame tab="overview">
      <Attention />
      <ClusterGaps />
      <HealthSection />
      <NodesSection />
      <UsageSection />
      <NodeAlerts />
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
    <Section id="cluster-alerts" title={t("alerts.nodes")} count={folded(data.items).length}>
      <div className="flex flex-col gap-2">
        <AlertList alerts={data.items} limit={ALERTS_SHOWN} />
        <RecentNote nodes />
        <Unusable errors={data.errors} />
      </div>
    </Section>
  )
}

function ClusterGaps() {
  const t = useT()
  const gaps = useQuery(clusterGapsQuery)
  const items = gaps.data?.items ?? []
  if (items.length === 0) return null
  return (
    <Section id="cluster-gaps" title={t("gap.title")} count={items.length}>
      <GapList gaps={items} />
    </Section>
  )
}

const ATTENTION_SHOWN = 5

/** The cluster's own problems, then its maintenance. */
function useRows() {
  const attention = useAttention()
  const list = useQuery(clusterProblemsQuery)
  const problems = list.data?.items.filter((problem) => !problem.project) ?? []
  return {
    pending: attention.pending || list.isPending,
    checked: attention.checked && list.data?.errors.length === 0,
    unreachable: attention.unreachable,
    rows: [
      ...problems.map((problem) => ({
        key: problem.id,
        health: problem.diagnosis.severity,
        problem,
      })),
      ...attention.items.map((item) => ({ key: item.key, health: item.health, item })),
    ],
  }
}

function Attention() {
  const t = useT()
  const { rows, pending, checked, unreachable } = useRows()
  if (pending) return null
  const worst = rows.length > 0 ? worstOf(rows.map((row) => row.health)) : undefined
  return (
    <>
      <PageState
        health={worst ?? (checked ? "ok" : "idle")}
        sentence={
          worst
            ? t("cluster.state.items", rows.length)
            : checked
              ? t("cluster.allClear")
              : unreachable
                ? t("cluster.cannotCheck")
                : t("cluster.notChecked")
        }
      />
      {worst ? (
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
              <p className="px-5 py-3 type-meta text-secondary">{t("cluster.notChecked")}</p>
            )}
          </Sheet>
        </Section>
      ) : null}
    </>
  )
}
