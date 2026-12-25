// Preparing a server for work on its machine: whether its replicas stay or move, what is on it, and
// after a move what is left and what waits. A move is `kubectl drain` in the cluster's kubectl terminal.
import { useMutation, useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"

import { isUnread, type Schemas } from "@/api/client"
import { clusterToolsQuery } from "@/api/cluster-tools"
import {
  applyNodeMaintenance,
  nodeDrainQuery,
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
import { useT } from "@/i18n"
import { openClusterKubectl } from "@/lib/dock"
import { store } from "@/lib/stores"
import { defaultDrain, drainCommand, validTimeout, type DrainOptions } from "@/model/drain"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Label } from "@zeabur-oss/design-system/components/label"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

type Choice = "keep" | "move"

/** The last dry run. The drawer closes for its terminal, and opens again as it was. */
const tried = store<{ node: string; options: DrainOptions } | undefined>(undefined)

function triedOn(node: string): DrainOptions | undefined {
  const last = tried.get()
  return last?.node === node ? last.options : undefined
}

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
  const before = triedOn(node.name)
  const [choice, setChoice] = useState<Choice>(before ? "move" : start)
  const [options, setOptions] = useState<DrainOptions>(before ?? defaultDrain)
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
  const dryRun = () => {
    tried.set({ node: node.name, options })
    openClusterKubectl({ command: drainCommand(node.name, options, true), run: true })
    onClose()
  }
  const move = (run: boolean) => {
    tried.set(undefined)
    openClusterKubectl({ command: drainCommand(node.name, options), run })
    onClose()
  }
  const moving = choice === "move"
  const blocked = blocker.pending || blocker.reason !== undefined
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
            <MoveButtons
              blocked={blocked}
              options={options}
              onDryRun={dryRun}
              onMove={() => move(true)}
            />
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
        <KeepOrMove
          cordoned={node.cordoned}
          blocked={blocker.reason}
          choice={choice}
          onChoose={setChoice}
        />
        <WhileOff node={node.name} warnings={plan.data?.warnings ?? []} />
        {plan.isError ? <Problem error={plan.error} /> : null}
        {keep.isError ? <Problem error={keep.error} /> : null}
        {moving ? (
          <>
            <OnServer
              node={node.name}
              deleteScratch={options.deleteEmptydirData}
              onDeleteScratch={(on) => setOptions({ ...options, deleteEmptydirData: on })}
            />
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

function KeepOrMove({
  cordoned,
  blocked,
  choice,
  onChoose,
}: {
  cordoned: boolean
  /** Why the replicas cannot move. */
  blocked: string | undefined
  choice: Choice
  onChoose: (choice: Choice) => void
}) {
  const t = useT()
  return (
    <RadioGroup
      aria-label={t("maint.choice")}
      value={choice}
      onValueChange={(value) => onChoose(value === "move" ? "move" : "keep")}
    >
      <RadioOption
        value="keep"
        disabled={cordoned}
        label={t("maint.keep")}
        description={cordoned ? t("maint.keep.already") : t("maint.keep.hint")}
      />
      <RadioOption
        value="move"
        disabled={blocked !== undefined}
        label={t("maint.move")}
        description={blocked ?? t("maint.move.hint")}
      />
    </RadioGroup>
  )
}

function MoveButtons({
  blocked,
  options,
  onDryRun,
  onMove,
}: {
  blocked: boolean
  options: DrainOptions
  onDryRun: () => void
  onMove: () => void
}) {
  const t = useT()
  return (
    <>
      <Button variant="outline" size="sm" disabled={blocked} onClick={onDryRun}>
        {t("maint.dryRun")}
      </Button>
      <Button size="sm" disabled={blocked || !validTimeout(options.timeout)} onClick={onMove}>
        {t("maint.move.run")}
      </Button>
    </>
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

/** A pod without a controller. */
const unmanaged = ({ workload }: Schemas.DrainedService) => workload.kind === "Pod"

/** The services a move touches: first those with something to know before it, then the others. */
function OnServer({
  node,
  deleteScratch,
  onDeleteScratch,
}: {
  node: string
  deleteScratch: boolean
  onDeleteScratch: (on: boolean) => void
}) {
  const t = useT()
  const drain = useQuery(nodeDrainQuery(node))
  const services = drain.data?.services ?? []
  const told = services.filter(
    (s) => s.localDisks.length > 0 || s.budgets.length > 0 || unmanaged(s),
  )
  const others = services.filter((s) => !told.includes(s))
  return (
    <DrawerSection title={t("maint.affects")}>
      {drain.isPending ? (
        <LoadingRows label={t("maint.checking")} rows={3} />
      ) : isUnread(drain) ? (
        <Problem error={drain.error} />
      ) : (
        <>
          <Sheet>
            <FoldedRows
              items={told}
              limit={SERVICES_SHOWN}
              keyOf={({ workload: w }) => `${w.namespace}/${w.kind}/${w.name}`}
            >
              {(service) => (
                <Entry health="warn" title={<Name of={service.workload} />}>
                  <Facts node={node} service={service} />
                </Entry>
              )}
            </FoldedRows>
            <Scratch
              services={services.filter(({ emptyDir }) => emptyDir)}
              allowed={deleteScratch}
              onAllow={onDeleteScratch}
            />
            {others.length > 0 ? (
              <Entry health="idle" title={t("maint.others", others.length)}>
                <FoldedNames names={others.map(nameOf)} />
              </Entry>
            ) : null}
            {services.length === 0 && drain.data.errors.length === 0 ? (
              <p className="px-5 py-4 type-body text-secondary">{t("maint.affects.none")}</p>
            ) : null}
          </Sheet>
          <UnreadKinds errors={drain.data.errors} />
        </>
      )}
    </DrawerSection>
  )
}

/** The services whose `emptyDir` files a move deletes, and whether it may. */
function Scratch({
  services,
  allowed,
  onAllow,
}: {
  services: Schemas.DrainedService[]
  allowed: boolean
  onAllow: (on: boolean) => void
}) {
  const t = useT()
  if (services.length === 0) return null
  return (
    <Entry health="warn" title={t("maint.scratch", services.length)}>
      <p className="text-pretty text-secondary">{t("maint.scratch.why")}</p>
      <FoldedNames names={services.map(nameOf)} />
      <div className="mt-1 flex items-start gap-2">
        <Checkbox
          id="drain-scratch"
          checked={allowed}
          onCheckedChange={(on) => onAllow(on === true)}
        />
        <Label htmlFor="drain-scratch">{t("maint.scratch.delete")}</Label>
      </div>
    </Entry>
  )
}

const Name = ({ of }: { of: Schemas.NodeWorkload }) => (
  <span translate="no">
    {of.name}
    <span className="ml-2 font-normal text-secondary">{of.namespace}</span>
  </span>
)

function Facts({ node, service }: { node: string; service: Schemas.DrainedService }) {
  const t = useT()
  const facts = [
    service.localDisks.length > 0 && t("maint.fact.localDisks", service.localDisks, node),
    service.budgets.length > 0 && t("maint.fact.budgets", service.budgets),
    unmanaged(service) && t("maint.fact.unmanaged"),
  ].filter((fact) => fact !== false)
  return facts.map((fact) => (
    <p key={fact} className="text-pretty text-secondary">
      {fact}
    </p>
  ))
}

/** During the maintenance of `node`: what is still on it, and what waits for a server. */
export function Leftovers({ node }: { node: string }) {
  const t = useT()
  const drain = useQuery(nodeDrainQuery(node))
  if (isUnread(drain)) return <Problem error={drain.error} />
  if (!drain.data) return null
  const { services, waiting, waitingPartial, errors } = drain.data
  return (
    <>
      {services.length + waiting.length > 0 || waitingPartial ? (
        <Sheet>
          {services.length > 0 ? (
            <Entry health="idle" title={t("maint.here", services.length)}>
              <FoldedNames names={services.map(nameOf)} />
            </Entry>
          ) : null}
          <FoldedRows
            items={waiting}
            limit={SERVICES_SHOWN}
            keyOf={({ workload, pod }) => `${workload.namespace}/${pod}`}
          >
            {({ workload, message }) => (
              <Entry health="warn" title={<Name of={workload} />}>
                <p className="text-pretty text-secondary">{t("maint.waiting")}</p>
                <p className="type-meta wrap-anywhere text-secondary" translate="no">
                  {message}
                </p>
              </Entry>
            )}
          </FoldedRows>
          {waitingPartial ? (
            <p className="px-5 py-4 type-body text-secondary">{t("maint.waiting.partial")}</p>
          ) : null}
        </Sheet>
      ) : null}
      <UnreadKinds errors={errors} />
    </>
  )
}

const FLAGS = {
  ignoreDaemonsets: "--ignore-daemonsets",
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
      <p className="type-meta text-pretty text-secondary">{t("maint.dryRun.hint")}</p>
      {open ? (
        <div className="flex flex-col gap-4">
          {(["ignoreDaemonsets", "force"] as const).map((key) => (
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
