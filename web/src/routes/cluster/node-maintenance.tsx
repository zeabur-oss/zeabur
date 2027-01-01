// What a person can do to a server, from its menu on the cluster page and on its own page.
import { useMutation, useQuery } from "@tanstack/react-query"
import type { ComponentType } from "react"
import ArrowsOutCardinalIcon from "~icons/ph/arrows-out-cardinal"
import CodeIcon from "~icons/ph/code"
import DotsThreeIcon from "~icons/ph/dots-three"
import PlayCircleIcon from "~icons/ph/play-circle"
import TrashIcon from "~icons/ph/trash"
import WrenchIcon from "~icons/ph/wrench"

import type { Schemas } from "@/api/client"
import { applySetting } from "@/api/queries/settings"
import { nodeMaintenancePlanQuery, refreshNodes } from "@/api/queries/nodes"
import { PlanFrame } from "@/components/cluster-plan"
import { useClusterGate } from "@/components/gate"
import { useT } from "@/i18n"
import { MaintainDrawer, useMoveBlocker } from "@/routes/cluster/server-maintain"
import { RemoveDialog } from "@/routes/cluster/server-remove"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Menu,
  MenuContent,
  MenuItem,
  MenuSeparator,
  MenuTrigger,
} from "@zeabur-oss/design-system/components/menu"

type NodeView = Schemas.NodeView
/** What a server's buttons and menu open. */
export type NodeOpen = "maintain" | "move" | "end" | "remove" | "yaml"

interface Item {
  icon: ComponentType<{ "aria-hidden"?: boolean | "true" }>
  label: string
  open: NodeOpen
}

/** The actions on a server the person may take, and its YAML. `main` is on a button beside it. */
export function NodeMenu({
  node,
  main,
  onOpen,
}: {
  node: NodeView
  main?: NodeOpen
  onOpen: (open: NodeOpen) => void
}) {
  const t = useT()
  const change = useClusterGate("changeNodes")
  const remove = useClusterGate("deleteNodes")
  const blocker = useMoveBlocker(node.name)
  const canMove = !blocker.pending && blocker.reason === undefined
  const items: Item[] = [
    ...(change.open && !node.cordoned
      ? [{ icon: WrenchIcon, label: t("maint.maintain"), open: "maintain" as const }]
      : []),
    ...(change.open && node.cordoned
      ? [{ icon: PlayCircleIcon, label: t("maint.end"), open: "end" as const }]
      : []),
    ...(change.open && node.cordoned && canMove
      ? [{ icon: ArrowsOutCardinalIcon, label: t("maint.move.run"), open: "move" as const }]
      : []),
    { icon: CodeIcon, label: t("maint.yaml"), open: "yaml" as const },
  ].filter(({ open }) => open !== main)
  return (
    <Menu>
      <MenuTrigger
        render={
          <Button variant="ghost" size="icon-sm" aria-label={t("maint.actions", node.name)} />
        }
      >
        <DotsThreeIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent align="end">
        {items.map(({ icon: Icon, label, open }) => (
          <MenuItem key={open} onClick={() => onOpen(open)}>
            <Icon aria-hidden="true" />
            {label}
          </MenuItem>
        ))}
        {remove.open ? (
          <>
            <MenuSeparator />
            <MenuItem onClick={() => onOpen("remove")}>
              <TrashIcon aria-hidden="true" />
              {t("maint.remove")}
            </MenuItem>
          </>
        ) : null}
      </MenuContent>
    </Menu>
  )
}

/** Maintain, or the end of it: the one main action while the server is in maintenance. */
export function MaintainButton({
  node,
  onOpen,
}: {
  node: NodeView
  onOpen: (open: NodeOpen) => void
}) {
  const t = useT()
  if (!useClusterGate("changeNodes").open) return null
  return node.cordoned ? (
    <Button size="sm" onClick={() => onOpen("end")}>
      {t("maint.end")}
    </Button>
  ) : (
    <Button variant="outline" size="sm" onClick={() => onOpen("maintain")}>
      {t("maint.maintain")}
    </Button>
  )
}

/** What is open on a server. */
export function NodeDialog({
  node,
  open,
  onOpen,
  onClose,
}: {
  node: NodeView
  open: Exclude<NodeOpen, "yaml">
  onOpen: (open: NodeOpen) => void
  onClose: () => void
}) {
  switch (open) {
    case "maintain":
      return <MaintainDrawer node={node} start="keep" onClose={onClose} />
    case "move":
      return <MaintainDrawer node={node} start="move" onClose={onClose} />
    case "end":
      return <EndDialog node={node.name} onClose={onClose} />
    case "remove":
      return <RemoveDialog node={node.name} onMove={() => onOpen("move")} onClose={onClose} />
  }
}

function EndDialog({ node, onClose }: { node: string; onClose: () => void }) {
  const t = useT()
  const plan = useQuery(nodeMaintenancePlanQuery(node, "uncordon"))
  const apply = useMutation({
    mutationFn: (planned: Schemas.MaintenancePlan) =>
      applySetting({ type: "nodeMaintenance", node, action: "uncordon" }, planned),
    onSuccess: onClose,
    onSettled: () => void refreshNodes(),
  })
  return (
    <PlanFrame
      title={t("maint.title.end", node)}
      plan={plan}
      apply={apply}
      action={t("maint.end")}
      wide={false}
      onClose={onClose}
    >
      {() => <p className="text-pretty">{t("maint.lead.end", node)}</p>}
    </PlanFrame>
  )
}
