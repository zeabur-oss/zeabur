import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import CaretRightIcon from "~icons/ph/caret-right"

import { isStatus, isUnreachable, type Schemas } from "@/api/client"
import { clusterAlertsQuery, clusterGapsQuery, clusterWarningsQuery } from "@/api/queries"
import { AlertList, RecentNote } from "@/components/alerts"
import { Unusable } from "@/components/refused"
import { folded, hasNews } from "@/model/alerts"
import { Ago } from "@/components/bits"
import { GapList } from "@/components/gaps"
import { Problem } from "@/components/problem"
import { FoldedRows, PageState, Sheet } from "@/components/section"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { ClusterFrame } from "@/routes/cluster/frame"
import { Forbidden } from "@/routes/cluster/forbidden"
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
      <WarningsSection />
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

const WARNINGS_SHOWN = 20
const WARNINGS_FIRST = 5

/** The last hour's warnings, folded: most pass by themselves. Nothing when there are none. */
function WarningsSection() {
  const t = useT()
  const warnings = useQuery(clusterWarningsQuery)
  const data = warnings.data
  if (warnings.isPending || (warnings.isError && isUnreachable(warnings.error))) return null
  if (data?.items.length === 0) return null
  return (
    <Collapsible defaultOpen={warnings.isError}>
      <section id="cluster-warnings" aria-labelledby="cluster-warnings-title">
        <h2 id="cluster-warnings-title">
          <CollapsibleTrigger variant="disclosure">
            <CaretRightIcon aria-hidden="true" />
            {t("cluster.warnings")}
            {data ? (
              <span className="type-meta text-tertiary tabular-nums">{data.totalSize}</span>
            ) : null}
          </CollapsibleTrigger>
        </h2>
        <CollapsibleContent>
          <div className="flex flex-col gap-3 pt-3">
            {data ? <WarningList data={data} /> : <WarningsUnread error={warnings.error} />}
          </div>
        </CollapsibleContent>
      </section>
    </Collapsible>
  )
}

function WarningsUnread({ error }: { error: unknown }) {
  const t = useT()
  if (!isStatus(error, 403)) return <Problem error={error} />
  return (
    <Forbidden
      error={error}
      what={t("cluster.whatWarnings")}
      missing={[{ group: "events.k8s.io", resources: ["events"] }]}
      role="overview"
    />
  )
}

function WarningList({ data }: { data: Schemas.ClusterEventList }) {
  const t = useT()
  const more = data.totalSize - WARNINGS_SHOWN
  const notes = [
    more > 0 ? t("cluster.moreWarnings", more) : "",
    data.partial ? t("cluster.partialEvents") : "",
  ].filter(Boolean)
  return (
    <>
      <Sheet>
        <FoldedRows
          items={data.items.slice(0, WARNINGS_SHOWN)}
          limit={WARNINGS_FIRST}
          keyOf={(event) => event.id}
        >
          {(event) => <WarningRow event={event} />}
        </FoldedRows>
      </Sheet>
      {notes.length > 0 ? (
        <p className="type-meta text-secondary">{notes.join(t("common.sep"))}</p>
      ) : null}
    </>
  )
}

function WarningRow({ event }: { event: Schemas.EventView }) {
  const t = useT()
  const namespace = event.origin.namespace ?? event.regarding?.namespace
  const object = event.regarding ? `${event.regarding.kind}/${event.regarding.name}` : ""
  return (
    <div className="flex flex-wrap items-baseline gap-x-3 gap-y-0.5 px-5 py-2.5">
      <StatusDot health="warn" className="self-center" />
      <span className="font-medium" translate="no">
        {event.reason}
      </span>
      {event.count > 1 ? <span className="type-meta text-secondary">×{event.count}</span> : null}
      <span
        className="w-full min-w-0 type-meta break-words text-secondary sm:w-auto sm:flex-1 sm:truncate"
        title={event.note}
      >
        {namespace ? (
          <Link
            to="/projects/$project"
            params={{ project: namespace }}
            search={{ events: "all" }}
            className="type-mono text-foreground hover:underline"
            translate="no"
          >
            {namespace}
          </Link>
        ) : null}
        {namespace && object ? " " : null}
        <span className="type-mono" translate="no">
          {object}
        </span>
        {event.note ? `${t("common.sep")}${event.note}` : null}
      </span>
      <Ago iso={event.lastSeenAt} className="type-meta text-secondary" />
    </div>
  )
}
