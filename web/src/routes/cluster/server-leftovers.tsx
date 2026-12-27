import { EmptyLine } from "@/components/empty-page"
// The maintenance of a server on its page: whether its replicas stay or leave, which are still
// leaving, and what waits for a server.
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { FoldedRows, FoldedNames } from "@/components/folded"
import { StatusDot } from "@/components/status"
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import { isUnread, type Schemas } from "@/api/client"
import { nodeDrainQuery } from "@/api/queries"
import { Problem } from "@/components/problem"
import { UnreadKinds } from "@/components/refused"
import { useT, type Translate } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { hasServicePage } from "@/model/drain"
import { Name, nameOf, SERVICES_SHOWN } from "@/routes/cluster/server-maintain"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"

const MAINTENANCE = new Set<Schemas.NodeIssueKind>(["cordoned", "draining", "maintenance"])

export const isMaintenance = ({ kind }: { kind: Schemas.NodeIssueKind }) => MAINTENANCE.has(kind)

/** Whether its replicas stay, are leaving or have left. */
function maintenanceText(
  t: Translate,
  node: Schemas.NodeView,
  kind: Schemas.NodeIssueKind,
): string {
  if (kind === "draining")
    return t("common.sentences", [
      t("server.leaving", node.movablePods ?? 0),
      t("node.draining.fix"),
    ])
  if (kind === "maintenance")
    return t("common.sentences", [t("node.maintenance.why"), t("node.maintenance.off")])
  return t("server.kept")
}

/** The rows of the maintenance in the page's first sheet. */
export function Maintenance({ node, issue }: { node: Schemas.NodeView; issue: Schemas.NodeIssue }) {
  const t = useT()
  const drain = useQuery(nodeDrainQuery(node.name)).data
  const leaving = issue.kind === "draining" ? (drain?.services ?? []) : []
  return (
    <>
      <ListRow
        as="div"
        leading={<StatusDot health={issue.health} />}
        title={t("server.noNew")}
        description={
          <div className="flex min-w-0 flex-col gap-0.5">
            <p className="text-pretty text-secondary">{maintenanceText(t, node, issue.kind)}</p>
            {leaving.length > 0 ? <FoldedNames names={leaving.map(nameOf)} /> : null}
          </div>
        }
      />
      <FoldedRows
        items={drain?.waiting ?? []}
        limit={SERVICES_SHOWN}
        keyOf={({ workload, pod }) => `${workload.namespace}/${pod}`}
      >
        {(waiting) => <Waiting waiting={waiting} />}
      </FoldedRows>
      {drain?.waitingPartial ? <EmptyLine>{t("maint.waiting.partial")}</EmptyLine> : null}
    </>
  )
}

function Waiting({ waiting: { workload, message } }: { waiting: Schemas.WaitingPod }) {
  const t = useT()
  return (
    <ListRow
      leading={<StatusDot health="warn" />}
      title={<Name of={workload} />}
      actions={
        hasServicePage(workload) ? (
          <Link
            {...serviceLink(workload.namespace, workload)}
            className={buttonVariants({ variant: "secondary" })}
          >
            {t("maint.waiting.view")}
          </Link>
        ) : null
      }
      description={
        <div className="flex min-w-0 flex-col gap-0.5">
          <p className="text-pretty text-secondary">{t("maint.waiting")}</p>
          <p className="type-meta wrap-anywhere text-secondary" translate="no">
            {message}
          </p>
        </div>
      }
    />
  )
}

/** What could not be read about the maintenance of `node`. */
export function MaintenanceUnread({ node }: { node: string }) {
  const drain = useQuery(nodeDrainQuery(node))
  if (isUnread(drain)) return <Problem error={drain.error} />
  return drain.data ? <UnreadKinds errors={drain.data.errors} /> : null
}
