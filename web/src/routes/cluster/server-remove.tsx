// Removing a server: what goes with it, and then the step that is left on the machine.
import { useMutation, useQuery } from "@tanstack/react-query"
import { useNavigate } from "@tanstack/react-router"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { applyNodeMaintenance, nodeMaintenancePlanQuery, nodesQuery, refresh } from "@/api/queries"
import { Command } from "@/components/bits"
import { Consequence, Frame } from "@/components/members/frame"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { useT, type Translate } from "@/i18n"
import { store } from "@/lib/stores"
import { useMoveBlocker } from "@/routes/cluster/server-maintain"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Label } from "@zeabur-oss/design-system/components/label"

/** The server just removed. Its card and its page are gone, so the cluster page has what is left
 * to do. */
const removed = store<Pick<Schemas.MaintenancePlan, "node" | "leave"> | undefined>(undefined)

/** What nobody gets back: the cluster, or the data on this machine alone. */
const NEEDS_CONFIRMATION = new Set<Schemas.MaintenanceWarning["type"]>([
  "onlyNode",
  "lastControlPlane",
  "localVolumes",
])

function warningText(t: Translate, warning: Schemas.MaintenanceWarning): string {
  switch (warning.type) {
    case "onlyNode":
      return t("maint.warn.onlyNode")
    case "lastControlPlane":
      return t("maint.warn.lastControlPlane")
    case "fewControlPlanes":
      return t("maint.warn.fewControlPlanes", warning.left)
    case "podsLeft":
      return t("maint.warn.podsLeft", warning.pods)
    case "localVolumes":
      return t(
        "maint.warn.localVolumes",
        warning.workloads.map(({ namespace, name }) => `${namespace}/${name}`),
      )
  }
}

export function RemoveDialog({
  node,
  onMove,
  onClose,
}: {
  node: string
  /** Opens the move of the replicas instead. */
  onMove: () => void
  onClose: () => void
}) {
  const t = useT()
  const navigate = useNavigate()
  const [confirmed, setConfirmed] = useState(false)
  const plan = useQuery(nodeMaintenancePlanQuery(node, "remove"))
  const { reason: cannotMove, pending } = useMoveBlocker(node)
  const apply = useMutation({
    mutationFn: (planned: Schemas.MaintenancePlan) =>
      applyNodeMaintenance(node, { request: { action: "remove" }, writes: planned.writes }),
    onSuccess: (_, planned) => {
      removed.set(planned)
      onClose()
      void navigate({ to: "/cluster" })
    },
    onSettled: () => void refresh(nodesQuery),
  })
  const ready = plan.isFetching ? undefined : plan.data
  const warnings = ready?.warnings ?? []
  const confirm = warnings.some(({ type }) => NEEDS_CONFIRMATION.has(type))
  const podsLeft = warnings.some(({ type }) => type === "podsLeft")
  return (
    <Frame
      title={t("maint.title.remove", node)}
      onClose={onClose}
      footer={
        <>
          <Button variant="ghost" size="sm" onClick={onClose}>
            {t("plan.cancel")}
          </Button>
          {podsLeft && !pending && cannotMove === undefined ? (
            <Button variant="outline" size="sm" onClick={onMove}>
              {t("maint.move.first")}
            </Button>
          ) : null}
          <Button
            variant="destructive"
            size="sm"
            disabled={!ready || (confirm && !confirmed)}
            loading={apply.isPending}
            onClick={() => ready && apply.mutate(ready)}
          >
            {t("maint.remove")}
          </Button>
        </>
      }
    >
      {plan.isPending || plan.isFetching ? (
        <LoadingRows label={t("plan.planning")} rows={3} />
      ) : plan.isError ? (
        <Problem error={plan.error} />
      ) : (
        <>
          <p className="text-pretty">{t("maint.lead.remove", node)}</p>
          {warnings.length > 0 ? (
            <Consequence>
              <ul className="flex flex-col gap-1">
                {warnings.map((warning) => (
                  <li key={warning.type}>{warningText(t, warning)}</li>
                ))}
              </ul>
            </Consequence>
          ) : null}
          {confirm ? (
            <div className="flex items-start gap-2">
              <Checkbox
                id="confirm-remove"
                checked={confirmed}
                onCheckedChange={(on) => setConfirmed(on === true)}
              />
              <Label htmlFor="confirm-remove">{t("maint.remove.confirm", node)}</Label>
            </div>
          ) : null}
        </>
      )}
      {apply.isError ? <Problem error={apply.error} /> : null}
    </Frame>
  )
}

/** The step left on the machine of the server just removed. */
export function RemovedServer() {
  const t = useT()
  const server = removed.useValue()
  if (!server) return null
  const { node, leave } = server
  const close = () => removed.set(undefined)
  return (
    <Frame
      title={t("maint.removed")}
      onClose={close}
      footer={
        <Button size="sm" onClick={close}>
          {t("maint.removed.done")}
        </Button>
      }
    >
      <p className="text-pretty">
        {leave.length > 0 ? t("maint.removed.lead", node) : t("maint.removed.unknown", node)}
      </p>
      {leave.map(({ by, command, deletesVolumes }) => (
        <div key={command} className="flex flex-col gap-2">
          {leave.length > 1 ? (
            <h3 className="text-sm font-medium">{t(`maint.removed.${by}`)}</h3>
          ) : null}
          <Command text={command} />
          <p className="type-meta text-secondary">
            {deletesVolumes ? t("maint.removed.deletes") : t("maint.removed.keeps", node)}
          </p>
        </div>
      ))}
    </Frame>
  )
}
