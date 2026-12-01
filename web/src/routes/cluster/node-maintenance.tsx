// A node's menu: stop or resume scheduling and remove the node, each a plan the person reviews;
// drain, as a kubectl command typed into the cluster's kubectl terminal.
import { keepPreviousData, useMutation, useQuery } from "@tanstack/react-query"
import { useEffect, useState, type ComponentType } from "react"
import ArrowsOutCardinalIcon from "~icons/ph/arrows-out-cardinal"
import DotsThreeIcon from "~icons/ph/dots-three"
import PauseCircleIcon from "~icons/ph/pause-circle"
import PlayCircleIcon from "~icons/ph/play-circle"
import TrashIcon from "~icons/ph/trash"

import type { Schemas } from "@/api/client"
import { clusterToolsQuery } from "@/api/cluster-tools"
import {
  applyNodeMaintenance,
  drainCommandQuery,
  nodeMaintenancePlanQuery,
  nodesQuery,
  refresh as refreshQuery,
} from "@/api/queries"
import { useClusterAdmin, useClusterGate } from "@/components/gate"
import { Consequence, Frame } from "@/components/members/frame"
import { LoadingRows } from "@/components/page"
import { useSecondsLeft } from "@/components/plan/expiry"
import { SealedFooter } from "@/components/plan/sealed-footer"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { openClusterKubectl } from "@/lib/dock"
import { defaultDrain, type DrainOptions } from "@/model/drain"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Label } from "@zeabur-oss/design-system/components/label"
import {
  Menu,
  MenuContent,
  MenuItem,
  MenuSeparator,
  MenuTrigger,
} from "@zeabur-oss/design-system/components/menu"

type NodeView = Schemas.NodeView
type NodeAction = Schemas.NodeAction
type RemovalWarning = Schemas.RemovalWarning
/** What the node menu opens. */
export type NodeOpen = NodeAction | "drain"

const refresh = () => {
  void refreshQuery(nodesQuery)
}

interface Item {
  icon: ComponentType<{ "aria-hidden"?: boolean | "true" }>
  label: string
  open: NodeOpen
}

/** The actions on a node the person may take; nothing when there is none. */
export function NodeMenu({
  node,
  className,
  onOpen,
}: {
  node: NodeView
  className?: string
  onOpen: (open: NodeOpen) => void
}) {
  const t = useT()
  const change = useClusterGate("changeNodes")
  const remove = useClusterGate("deleteNodes")
  const admin = useClusterAdmin()
  const tools = useQuery({ ...clusterToolsQuery, enabled: admin })
  const items: Item[] = [
    ...(change.open
      ? [
          node.cordoned
            ? { icon: PlayCircleIcon, label: t("maint.uncordon"), open: "uncordon" as const }
            : { icon: PauseCircleIcon, label: t("maint.cordon"), open: "cordon" as const },
        ]
      : []),
    ...(tools.data?.available
      ? [{ icon: ArrowsOutCardinalIcon, label: t("maint.drain"), open: "drain" as const }]
      : []),
  ]
  if (items.length === 0 && !remove.open) return null
  return (
    <div className={className}>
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
              {items.length > 0 ? <MenuSeparator /> : null}
              <MenuItem onClick={() => onOpen("remove")}>
                <TrashIcon aria-hidden="true" />
                {t("maint.remove")}
              </MenuItem>
            </>
          ) : null}
        </MenuContent>
      </Menu>
    </div>
  )
}

/** The dialog open on a node. */
export function NodeDialog({
  node,
  action,
  onClose,
}: {
  node: string
  action?: NodeOpen
  onClose: () => void
}) {
  if (!action) return null
  if (action === "drain") return <DrainDialog node={node} onClose={onClose} />
  return <MaintenanceDialog key={action} node={node} action={action} onClose={onClose} />
}

/** The common `kubectl drain` flags, then the command typed into the kubectl terminal. */
function DrainDialog({ node, onClose }: { node: string; onClose: () => void }) {
  const t = useT()
  const [options, setOptions] = useState<DrainOptions>(defaultDrain)
  const set = (patch: Partial<DrainOptions>) => setOptions({ ...options, ...patch })
  const [timeout, setTimeoutSettled] = useState(options.timeout)
  useEffect(() => {
    const timer = setTimeout(() => setTimeoutSettled(options.timeout), 400)
    return () => clearTimeout(timer)
  }, [options.timeout])
  const drain = useQuery({
    ...drainCommandQuery(node, {
      ignoreDaemonsets: options.ignoreDaemonsets,
      deleteEmptydirData: options.deleteEmptydirData,
      force: options.force,
      timeout: timeout || undefined,
    }),
    placeholderData: keepPreviousData,
  })
  const command = drain.data?.command
  const ready = command !== undefined && timeout === options.timeout && !drain.isPlaceholderData
  const open = (run: boolean) => {
    if (!command) return
    openClusterKubectl({ command, run })
    onClose()
  }
  const flag = (key: "ignoreDaemonsets" | "deleteEmptydirData" | "force", name: string) => (
    <div className="flex items-start gap-2">
      <Checkbox
        id={`drain-${key}`}
        checked={options[key]}
        onCheckedChange={(on) => set({ [key]: on === true })}
      />
      <div className="flex flex-col gap-0.5">
        <Label htmlFor={`drain-${key}`}>{t(`maint.drain.${key}`)}</Label>
        <code className="type-meta text-muted-foreground" translate="no">
          {name}
        </code>
      </div>
    </div>
  )
  return (
    <Frame
      title={t("maint.title.drain", node)}
      onClose={onClose}
      footer={
        <>
          <Button variant="ghost" size="sm" onClick={onClose}>
            {t("plan.cancel")}
          </Button>
          <Button variant="outline" size="sm" disabled={!ready} onClick={() => open(false)}>
            {t("maint.drain.open")}
          </Button>
          <Button size="sm" disabled={!ready} onClick={() => open(true)}>
            {t("maint.drain.run")}
          </Button>
        </>
      }
    >
      <p>{t("maint.lead.drain", node)}</p>
      {flag("ignoreDaemonsets", "--ignore-daemonsets")}
      {flag("deleteEmptydirData", "--delete-emptydir-data")}
      {flag("force", "--force")}
      <div className="flex flex-col gap-1.5">
        <Label htmlFor="drain-timeout">{t("maint.drain.timeout")}</Label>
        <Input
          id="drain-timeout"
          className="w-32"
          placeholder="5m"
          value={options.timeout}
          aria-invalid={drain.isError}
          onChange={(event) => set({ timeout: event.target.value.trim() })}
        />
      </div>
      <pre
        className="rounded-md bg-muted px-3 py-2 break-all whitespace-pre-wrap type-mono"
        translate="no"
      >
        {command}
      </pre>
      {drain.isError && !drain.isFetching && <Problem error={drain.error} />}
    </Frame>
  )
}

function warningText(t: ReturnType<typeof useT>, warning: RemovalWarning): string {
  switch (warning.kind) {
    case "onlyNode":
      return t("maint.warn.onlyNode")
    case "lastControlPlane":
      return t("maint.warn.lastControlPlane")
    case "fewControlPlanes":
      return t("maint.warn.fewControlPlanes", warning.left)
    case "podsLeft":
      return t("maint.warn.podsLeft", warning.pods)
    case "localVolumes":
      return t("maint.warn.localVolumes", warning.pods)
  }
}

function PlanSummary({ plan, action }: { plan: Schemas.MaintenancePlan; action: NodeAction }) {
  const t = useT()
  return (
    <>
      {plan.warnings.length > 0 ? (
        <Consequence>
          <ul className="flex list-disc flex-col gap-1 pl-4">
            {plan.warnings.map((warning) => (
              <li key={warning.kind}>{warningText(t, warning)}</li>
            ))}
          </ul>
        </Consequence>
      ) : null}
      <p>{t(`maint.lead.${action}`, plan.node)}</p>
      {action === "remove" ? <p>{t("maint.remove.after")}</p> : null}
    </>
  )
}

function MaintenanceDialog({
  node,
  action,
  onClose,
}: {
  node: string
  action: NodeAction
  onClose: () => void
}) {
  const t = useT()
  const plan = useQuery(nodeMaintenancePlanQuery(node, action))
  const apply = useMutation({
    mutationFn: (token: string) => applyNodeMaintenance(node, { token }),
    onSuccess: () => {
      refresh()
      onClose()
    },
    onError: refresh,
  })
  const left = useSecondsLeft(plan.data?.expiresAt)
  const ready = plan.data && !plan.isFetching
  return (
    <Frame
      title={t(`maint.title.${action}`, node)}
      onClose={onClose}
      footer={
        <SealedFooter
          left={left}
          ready={Boolean(ready)}
          back={
            <Button variant="ghost" size="sm" onClick={onClose}>
              {t("plan.cancel")}
            </Button>
          }
          onReplan={() => void plan.refetch()}
        >
          <Button
            size="sm"
            disabled={!ready}
            loading={apply.isPending}
            onClick={() => plan.data && apply.mutate(plan.data.token)}
          >
            {t("plan.apply")}
          </Button>
        </SealedFooter>
      }
    >
      {plan.isPending || plan.isFetching ? (
        <LoadingRows label={t("plan.planning")} rows={3} />
      ) : plan.isError ? (
        <Problem error={plan.error} />
      ) : (
        <PlanSummary plan={plan.data} action={action} />
      )}
      {apply.isError ? <Problem error={apply.error} /> : null}
    </Frame>
  )
}
