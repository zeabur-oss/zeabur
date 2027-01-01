// Removing a server: what goes with it, and then the step that is left on the machine.
import { useMutation, useQuery } from "@tanstack/react-query"
import { useNavigate } from "@tanstack/react-router"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { applySetting } from "@/api/queries/settings"
import { nodeMaintenancePlanQuery, refreshNodes } from "@/api/queries/nodes"
import { Command } from "@/components/bits"
import { PlanFrame } from "@/components/cluster-plan"
import { Consequence, Frame } from "@/components/members/frame"
import { UnreadKinds } from "@/components/refused"
import { useT, type Translate } from "@/i18n"
import { store } from "@/lib/stores"
import { cn } from "@/lib/utils"
import { ConfirmEffects } from "@/routes/cluster/confirm-effects"
import { useMoveBlocker } from "@/routes/cluster/server-maintain"
import { Button } from "@zeabur-oss/design-system/components/button"

/** The server just removed. Its card and its page are gone, so the cluster page has what is left
 * to do. */
const removed = store<Pick<Schemas.MaintenancePlan, "node" | "leave"> | undefined>(undefined)

/** What nobody gets back: the cluster, or the data on this machine alone, or that one of them was not
 * read. */
const NEEDS_CONFIRMATION = new Set<Schemas.MaintenanceWarning["type"]>([
  "onlyNode",
  "lastControlPlane",
  "noMajority",
  "localDisks",
  "serversNotChecked",
  "dataNotChecked",
])

function warningText(t: Translate, node: string, warning: Schemas.MaintenanceWarning): string {
  switch (warning.type) {
    case "onlyNode":
      return t("maint.warn.onlyNode")
    case "lastControlPlane":
      return t("maint.warn.lastControlPlane")
    case "noMajority":
      return t("maint.off.noMajority", node)
    case "fewControlPlanes":
      return t("maint.warn.fewControlPlanes", warning.left)
    case "serversNotChecked":
      return t("maint.warn.serversNotChecked")
    case "dataNotChecked":
      return t("maint.warn.dataNotChecked")
    case "podsLeft":
      return t("maint.warn.podsLeft", warning.pods)
    case "localDisks":
      return t("maint.warn.localDisks", warning.disks)
  }
}

export const needsConfirmation = ({ warnings }: Pick<Schemas.MaintenancePlan, "warnings">) =>
  warnings.some(({ type }) => NEEDS_CONFIRMATION.has(type))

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
  const apply = useMutation({
    mutationFn: (planned: Schemas.MaintenancePlan) =>
      applySetting({ type: "nodeMaintenance", node, action: "remove" }, planned),
    onSuccess: (_, planned) => {
      removed.set(planned)
      onClose()
      void navigate({ to: "/cluster" })
    },
    onSettled: () => void refreshNodes(),
  })
  const podsLeft = plan.data?.warnings.some(({ type }) => type === "podsLeft")
  return (
    <PlanFrame
      title={t("maint.title.remove", node)}
      plan={plan}
      apply={apply}
      action={t("maint.remove")}
      destructive
      ready={(data) => data !== undefined && (confirmed || !needsConfirmation(data))}
      wide={false}
      other={podsLeft ? <MoveFirst node={node} onMove={onMove} /> : null}
      onClose={onClose}
    >
      {(data) => (
        <Consequences
          plan={data}
          confirmed={needsConfirmation(data) ? confirmed : undefined}
          onConfirm={setConfirmed}
        />
      )}
    </PlanFrame>
  )
}

function MoveFirst({ node, onMove }: { node: string; onMove: () => void }) {
  const t = useT()
  const { pending, reason } = useMoveBlocker(node)
  if (pending || reason !== undefined) return null
  return (
    <Button variant="outline" size="sm" onClick={onMove}>
      {t("maint.move.first")}
    </Button>
  )
}

/** What the removal does; `confirmed` is absent when it needs no second confirmation. */
function Consequences({
  plan: { node, warnings, errors },
  confirmed,
  onConfirm,
}: {
  plan: Schemas.MaintenancePlan
  confirmed: boolean | undefined
  onConfirm: (confirmed: boolean) => void
}) {
  const t = useT()
  return (
    <>
      <p className="text-pretty">{t("maint.lead.remove", node)}</p>
      {warnings.length > 0 ? (
        <Consequence>
          <ul className="flex flex-col gap-1">
            {warnings.map((warning) => (
              <li key={warning.type}>{warningText(t, node, warning)}</li>
            ))}
          </ul>
        </Consequence>
      ) : null}
      <UnreadKinds errors={errors} />
      {confirmed === undefined ? null : (
        <ConfirmEffects
          id="confirm-remove"
          text={t("maint.remove.confirm", node)}
          confirmed={confirmed}
          onConfirm={onConfirm}
        />
      )}
    </>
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
          <p className={cn("type-meta", deletesVolumes ? "text-warn-strong" : "text-secondary")}>
            {deletesVolumes ? t("maint.removed.deletes") : t("maint.removed.keeps", node)}
          </p>
        </div>
      ))}
    </Frame>
  )
}
