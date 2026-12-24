// A node's menu: stop or resume scheduling and remove the node, each a plan the person reviews;
// drain, as a kubectl command typed into the cluster's kubectl terminal.
import { useMutation, useQuery } from "@tanstack/react-query"
import { useState, type ComponentType } from "react"
import ArrowsOutCardinalIcon from "~icons/ph/arrows-out-cardinal"
import CodeIcon from "~icons/ph/code"
import DotsThreeIcon from "~icons/ph/dots-three"
import PauseCircleIcon from "~icons/ph/pause-circle"
import PlayCircleIcon from "~icons/ph/play-circle"
import TrashIcon from "~icons/ph/trash"

import type { Schemas } from "@/api/client"
import { clusterToolsQuery } from "@/api/cluster-tools"
import {
  applyNodeMaintenance,
  nodeDrainPreviewQuery,
  nodeMaintenancePlanQuery,
  nodesQuery,
  refresh as refreshQuery,
} from "@/api/queries"
import { useClusterAdmin, useClusterGate } from "@/components/gate"
import { Consequence, Frame } from "@/components/members/frame"
import { LoadingRows } from "@/components/page"
import { SealedFooter } from "@/components/plan/sealed-footer"
import { Problem } from "@/components/problem"
import { RefusedKinds } from "@/components/refused"
import { useT } from "@/i18n"
import { openClusterKubectl } from "@/lib/dock"
import { defaultDrain, drainCommand, validTimeout, type DrainOptions } from "@/model/drain"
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
export type NodeOpen = NodeAction | "drain" | "yaml"

const refresh = () => {
  void refreshQuery(nodesQuery)
}

interface Item {
  icon: ComponentType<{ "aria-hidden"?: boolean | "true" }>
  label: string
  open: NodeOpen
}

/** The actions on a node the person may take, and its YAML. */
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
    { icon: CodeIcon, label: t("maint.yaml"), open: "yaml" },
  ]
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
              <MenuSeparator />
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
  action?: Exclude<NodeOpen, "yaml">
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
  const timeoutOk = validTimeout(options.timeout)
  const open = (run: boolean) => {
    openClusterKubectl({ command: drainCommand(node, options), run })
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
          <Button variant="outline" size="sm" disabled={!timeoutOk} onClick={() => open(false)}>
            {t("maint.drain.open")}
          </Button>
          <Button size="sm" disabled={!timeoutOk} onClick={() => open(true)}>
            {t("maint.drain.run")}
          </Button>
        </>
      }
    >
      <p>{t("maint.lead.drain", node)}</p>
      <DrainBlockers node={node} />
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
          aria-invalid={!timeoutOk}
          onChange={(event) => set({ timeout: event.target.value.trim() })}
        />
      </div>
      <pre
        className="rounded-md bg-muted px-3 py-2 break-all whitespace-pre-wrap type-mono"
        translate="no"
      >
        {drainCommand(node, options)}
      </pre>
    </Frame>
  )
}

/** The replicas a drain of `node` would wait on, read before the command runs. */
function DrainBlockers({ node }: { node: string }) {
  const t = useT()
  const preview = useQuery(nodeDrainPreviewQuery(node))
  if (preview.isPending) return <LoadingRows label={t("maint.drain.checking")} rows={2} />
  if (preview.isError) return <Problem error={preview.error} />
  const { refused, stuck, errors } = preview.data
  const pod = (p: { namespace: string; name: string }) => (
    <code className="type-mono" translate="no">
      {p.namespace}/{p.name}
    </code>
  )
  return (
    <>
      {refused.length > 0 ? (
        <Consequence>
          <p>{t("maint.drain.refused")}</p>
          <ul className="flex list-disc flex-col gap-1 pl-4">
            {refused.map((p) => (
              <li key={`${p.namespace}/${p.name}`}>
                {pod(p)} {t("maint.drain.refusedBy", p.budget, p.disruptionsAllowed)}
              </li>
            ))}
          </ul>
        </Consequence>
      ) : null}
      {stuck.length > 0 ? (
        <Consequence>
          <p>{t("maint.drain.stuck")}</p>
          <ul className="flex list-disc flex-col gap-1 pl-4">
            {stuck.map((p) => (
              <li key={`${p.namespace}/${p.name}`}>
                {pod(p)}{" "}
                {p.reason.type === "localVolume"
                  ? t("maint.drain.stuck.localVolume", p.reason.claim, p.reason.volume)
                  : t("maint.drain.stuck.nodeSelector")}
              </li>
            ))}
          </ul>
        </Consequence>
      ) : null}
      {refused.length === 0 && stuck.length === 0 && errors.length === 0 ? (
        <p className="text-muted-foreground">{t("maint.drain.clear")}</p>
      ) : null}
      <RefusedKinds errors={errors} line />
    </>
  )
}

function warningText(t: ReturnType<typeof useT>, warning: RemovalWarning): string {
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
              <li key={warning.type}>{warningText(t, warning)}</li>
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
    mutationFn: (planned: Schemas.MaintenancePlan) =>
      applyNodeMaintenance(node, { request: { action }, writes: planned.writes }),
    onSuccess: () => {
      refresh()
      onClose()
    },
    onError: refresh,
  })
  const ready = plan.data && !plan.isFetching
  return (
    <Frame
      title={t(`maint.title.${action}`, node)}
      onClose={onClose}
      footer={
        <SealedFooter
          left={undefined}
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
            onClick={() => plan.data && apply.mutate(plan.data)}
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
