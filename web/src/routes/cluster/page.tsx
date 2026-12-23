import { useQuery } from "@tanstack/react-query"

import { clusterAlertsQuery, clusterGapsQuery } from "@/api/queries"
import { AlertList, RecentNote } from "@/components/alerts"
import { Unusable } from "@/components/refused"
import { folded, hasNews } from "@/model/alerts"
import { GapList } from "@/components/gaps"
import { FoldedRows, PageState, Sheet } from "@/components/section"
import { useT } from "@/i18n"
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

function Attention() {
  const t = useT()
  const { items, pending, checked, unreachable } = useAttention()
  if (pending) return null
  const [worst] = items
  return (
    <>
      <PageState
        health={worst?.health ?? (checked ? "ok" : "idle")}
        sentence={
          worst
            ? t("cluster.state.items", items.length)
            : checked
              ? t("cluster.allClear")
              : unreachable
                ? t("cluster.cannotCheck")
                : t("cluster.notChecked")
        }
      />
      {worst ? (
        <Section id="cluster-attention" title={t("attention.title")} count={items.length}>
          <Sheet>
            <FoldedRows items={items} limit={ATTENTION_SHOWN} keyOf={(item) => item.key}>
              {(item) => <AttentionEntry item={item} />}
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
