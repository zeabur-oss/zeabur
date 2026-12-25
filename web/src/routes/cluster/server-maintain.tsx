// Preparing a server for work on its machine: whether its replicas stay or move, and what a move
// does to each service. A move is `kubectl drain` in the cluster's kubectl terminal.
import { useMutation, useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"

import { isUnread, type Schemas } from "@/api/client"
import { clusterToolsQuery } from "@/api/cluster-tools"
import {
  applyNodeMaintenance,
  nodeDrainPreviewQuery,
  nodeMaintenancePlanQuery,
  nodesQuery,
  refresh,
} from "@/api/queries"
import { Command } from "@/components/bits"
import { useClusterAdmin } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { FormDrawer } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"
import { UnreadKinds } from "@/components/refused"
import { Entry, FoldedNames, FoldedRows, Sheet } from "@/components/section"
import { useT, type Translate } from "@/i18n"
import { openClusterKubectl } from "@/lib/dock"
import { defaultDrain, drainCommand, validTimeout, type DrainOptions } from "@/model/drain"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Label } from "@zeabur-oss/design-system/components/label"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

type Choice = "keep" | "move"

/** Why the replicas of `node` cannot move; nothing when they can. */
export function useMoveBlocker(node: string): { pending: boolean; reason?: string } {
  const t = useT()
  const admin = useClusterAdmin()
  const tools = useQuery({ ...clusterToolsQuery, enabled: admin })
  const nodes = useQuery(nodesQuery)
  if (nodes.isPending || (admin && tools.isPending)) return { pending: true }
  if (!nodes.data) return { pending: false, reason: t("maint.move.notRead") }
  const elsewhere = nodes.data.items.some(
    (other) =>
      other.name !== node &&
      !other.cordoned &&
      !other.issues.some((issue) => issue.kind === "notReady"),
  )
  if (!elsewhere) return { pending: false, reason: t("maint.move.noServer") }
  if (!tools.data?.available) return { pending: false, reason: t("maint.move.noTerminal") }
  return { pending: false }
}

export function MaintainDrawer({
  node,
  start,
  onClose,
}: {
  node: Schemas.NodeView
  start: Choice
  onClose: () => void
}) {
  const t = useT()
  const [choice, setChoice] = useState<Choice>(start)
  const [options, setOptions] = useState<DrainOptions>(defaultDrain)
  const blocker = useMoveBlocker(node.name)
  const plan = useQuery(nodeMaintenancePlanQuery(node.name, "cordon"))
  const keep = useMutation({
    mutationFn: (planned: Schemas.MaintenancePlan) =>
      applyNodeMaintenance(node.name, {
        request: { action: "cordon" },
        writes: planned.writes,
      }),
    onSuccess: onClose,
    onSettled: () => void refresh(nodesQuery),
  })
  const move = (run: boolean) => {
    openClusterKubectl({ command: drainCommand(node.name, options), run })
    onClose()
  }
  const moving = choice === "move"
  return (
    <FormDrawer
      title={t("maint.title.maintain", node.name)}
      description={t("maint.lead.maintain")}
      onClose={onClose}
      footer={
        <div className="flex items-center justify-end gap-2">
          <Button variant="ghost" size="sm" onClick={onClose}>
            {t("plan.cancel")}
          </Button>
          {moving ? (
            <Button
              size="sm"
              disabled={
                blocker.pending || blocker.reason !== undefined || !validTimeout(options.timeout)
              }
              onClick={() => move(true)}
            >
              {t("maint.move.run")}
            </Button>
          ) : (
            <Button
              size="sm"
              disabled={!plan.data || plan.isFetching}
              loading={keep.isPending}
              onClick={() => plan.data && keep.mutate(plan.data)}
            >
              {t("maint.start")}
            </Button>
          )}
        </div>
      }
    >
      <div className="flex flex-col gap-6">
        <RadioGroup
          aria-label={t("maint.choice")}
          value={choice}
          onValueChange={(value) => setChoice(value === "move" ? "move" : "keep")}
        >
          <RadioOption
            value="keep"
            disabled={node.cordoned}
            label={t("maint.keep")}
            description={node.cordoned ? t("maint.keep.already") : t("maint.keep.hint")}
          />
          <RadioOption
            value="move"
            disabled={blocker.reason !== undefined}
            label={t("maint.move")}
            description={blocker.reason ?? t("maint.move.hint")}
          />
        </RadioGroup>
        <WhileOff node={node.name} warnings={plan.data?.warnings ?? []} />
        {plan.isError ? <Problem error={plan.error} /> : null}
        {keep.isError ? <Problem error={keep.error} /> : null}
        {moving ? (
          <>
            <Affected node={node.name} />
            <DrainCommand
              node={node.name}
              options={options}
              onChange={setOptions}
              onFill={() => move(false)}
            />
          </>
        ) : null}
      </div>
    </FormDrawer>
  )
}

/** What stops with the machine, whichever way it is prepared. */
function WhileOff({ node, warnings }: { node: string; warnings: Schemas.MaintenanceWarning[] }) {
  const t = useT()
  const unread = warnings.some(({ type }) => type === "serversNotChecked")
  const [text] = warnings.flatMap(({ type }) =>
    type === "onlyNode" ||
    type === "lastControlPlane" ||
    type === "noMajority" ||
    type === "serversNotChecked"
      ? [t(`maint.off.${type}`, node)]
      : [],
  )
  if (!text) return null
  return (
    <Sheet>
      <Entry health="warn" title={t(unread ? "maint.warn.serversNotChecked" : "maint.off")}>
        <p className="text-pretty text-secondary">{text}</p>
      </Entry>
    </Sheet>
  )
}

function DrawerSection({
  title,
  action,
  children,
}: {
  title: string
  action?: ReactNode
  children: ReactNode
}) {
  return (
    <section aria-label={title} className="flex min-w-0 flex-col gap-3">
      <div className="flex min-h-8 items-center justify-between gap-3">
        <h3 className="text-sm font-medium text-main">{title}</h3>
        {action}
      </div>
      {children}
    </section>
  )
}

const SERVICES_SHOWN = 5

const nameOf = ({ workload: w }: Schemas.DrainedService) => `${w.namespace}/${w.name}`

/** The services a move touches: first those that stop, one by one or for a short time together, then
 * those it waits for, then the others. */
function Affected({ node }: { node: string }) {
  const t = useT()
  const preview = useQuery(nodeDrainPreviewQuery(node))
  const services = preview.data?.services ?? []
  const brief = services.filter(({ effects }) => only(effects, "interrupted"))
  const waiting = services.filter(({ effects }) => only(effects, "held"))
  const others = services.filter(({ effects }) => effects.length === 0)
  const hurt = services.filter((s) => ![...brief, ...waiting, ...others].includes(s))
  return (
    <DrawerSection title={t("maint.affects")}>
      {preview.isPending ? (
        <LoadingRows label={t("maint.checking")} rows={3} />
      ) : isUnread(preview) ? (
        <Problem error={preview.error} />
      ) : (
        <>
          <Sheet>
            <Touched node={node} services={hurt} />
            {brief.length > 0 ? (
              <Entry health="idle" title={t("maint.brief", brief.length)}>
                <p className="text-pretty text-secondary">{t("maint.brief.why")}</p>
                <FoldedNames names={brief.map(nameOf)} />
              </Entry>
            ) : null}
            <Touched node={node} services={waiting} />
            <ScratchFiles services={services} />
            {others.length > 0 ? (
              <Others names={others.map(nameOf)} known={preview.data.podScan === "complete"} />
            ) : null}
            {services.length === 0 ? (
              <p className="px-5 py-4 type-body text-secondary">{t("maint.affects.none")}</p>
            ) : null}
          </Sheet>
          <p className="type-meta text-pretty text-secondary">{t("maint.move.unchecked")}</p>
          <UnreadKinds errors={preview.data.errors} />
        </>
      )}
    </DrawerSection>
  )
}

function ScratchFiles({ services }: { services: Schemas.DrainedService[] }) {
  const t = useT()
  const pods = services.flatMap(({ workload, scratchPods }) =>
    scratchPods.map((pod) => `${workload.namespace}/${pod}`),
  )
  if (pods.length === 0) return null
  return (
    <Entry health="warn" title={t("maint.scratch", pods.length)}>
      <p className="text-pretty text-secondary">{t("maint.scratch.why")}</p>
      <FoldedNames names={pods} />
    </Entry>
  )
}

function Touched({ node, services }: { node: string; services: Schemas.DrainedService[] }) {
  const t = useT()
  return (
    <FoldedRows
      items={services}
      limit={SERVICES_SHOWN}
      keyOf={({ workload: w }) => `${w.namespace}/${w.kind}/${w.name}`}
    >
      {({ workload, effects }) => (
        <Entry
          health="warn"
          title={
            <span translate="no">
              {workload.name}
              <span className="ml-2 font-normal text-secondary">{workload.namespace}</span>
            </span>
          }
        >
          {effects.map((effect) => (
            <p key={effect.type} className="text-pretty text-secondary">
              {effectText(t, node, effect)}
            </p>
          ))}
        </Entry>
      )}
    </FoldedRows>
  )
}

/** The services with nothing against the move. Without every replica read, a stop is not ruled out. */
function Others({ names, known }: { names: string[]; known: boolean }) {
  const t = useT()
  return (
    <Entry health={known ? "ok" : "idle"} title={t("maint.others", names.length)}>
      <p className="text-pretty text-secondary">
        {known ? t("maint.others.stay") : t("maint.others.unknown")}
      </p>
      <FoldedNames names={names} shown={0} />
    </Entry>
  )
}

const only = (effects: Schemas.DrainEffect[], wanted: Schemas.DrainEffect["type"]) =>
  effects.length > 0 && effects.every(({ type }) => type === wanted)

function heldText(t: Translate, effect: Extract<Schemas.DrainEffect, { type: "held" }>): string {
  if (effect.disruptionsAllowed > 0) return t("maint.effect.turns", effect.disruptionsAllowed)
  return t(effect.onlyHere ? "maint.effect.heldAlone" : "maint.effect.held")
}

function effectText(t: Translate, node: string, effect: Schemas.DrainEffect): string {
  switch (effect.type) {
    case "localVolume":
      return t("maint.effect.localVolume", effect.claim, node)
    case "noOtherNode":
      return t("maint.effect.noOtherNode")
    case "refused":
      return t("maint.effect.refused", effect.budgets)
    case "notChecked":
      return t("maint.effect.notChecked")
    case "held":
      return heldText(t, effect)
    case "unmanaged":
      return t("maint.effect.unmanaged")
    case "interrupted":
      return t("maint.effect.interrupted")
  }
}

const FLAGS = {
  ignoreDaemonsets: "--ignore-daemonsets",
  deleteEmptydirData: "--delete-emptydir-data",
  force: "--force",
} as const

function DrainCommand({
  node,
  options,
  onChange,
  onFill,
}: {
  node: string
  options: DrainOptions
  onChange: (options: DrainOptions) => void
  onFill: () => void
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const timeoutOk = validTimeout(options.timeout)
  return (
    <DrawerSection
      title={t("maint.command")}
      action={
        <Button variant="ghost" size="sm" aria-expanded={open} onClick={() => setOpen(!open)}>
          {t("maint.options")}
        </Button>
      }
    >
      <Command text={drainCommand(node, options)} />
      {open ? (
        <div className="flex flex-col gap-4">
          {(["ignoreDaemonsets", "deleteEmptydirData", "force"] as const).map((key) => (
            <div key={key} className="flex items-start gap-2">
              <Checkbox
                id={`drain-${key}`}
                checked={options[key]}
                onCheckedChange={(on) => onChange({ ...options, [key]: on === true })}
              />
              <div className="flex flex-col gap-0.5">
                <Label htmlFor={`drain-${key}`}>{t(`maint.drain.${key}`)}</Label>
                <code className="type-meta text-secondary" translate="no">
                  {FLAGS[key]}
                </code>
              </div>
            </div>
          ))}
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="drain-timeout">{t("maint.drain.timeout")}</Label>
            <Input
              id="drain-timeout"
              className="w-32"
              placeholder="5m"
              value={options.timeout}
              aria-invalid={!timeoutOk}
              onChange={(event) => onChange({ ...options, timeout: event.target.value.trim() })}
            />
          </div>
          <Button
            variant="outline"
            size="sm"
            className="self-start"
            disabled={!timeoutOk}
            onClick={onFill}
          >
            {t("maint.drain.open")}
          </Button>
        </div>
      ) : null}
    </DrawerSection>
  )
}
