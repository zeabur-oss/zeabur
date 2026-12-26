import { EmptyLine } from "@/components/empty-page"
// Preparing a server for work on its machine: whether its replicas stay or move, and what is on it.
// A move is `kubectl drain` in the cluster's kubectl terminal.
import {
  CollapsibleTrigger,
  CollapsibleContent,
  Collapsible,
} from "@zeabur-oss/design-system/components/collapsible"
import { Section } from "@zeabur-oss/design-system/components/section"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Card } from "@zeabur-oss/design-system/components/card"
import { FoldedRows, FoldedNames } from "@/components/folded"
import { StatusDot } from "@/components/status"
import { useMutation, useQuery } from "@tanstack/react-query"
import { useEffect, useId, useState } from "react"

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
import { useT } from "@/i18n"
import { openClusterKubectl } from "@/lib/dock"
import { store } from "@/lib/stores"
import {
  defaultDrain,
  drainCommand,
  needsPermission,
  unmanaged,
  validTimeout,
  type DrainOptions,
} from "@/model/drain"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Label } from "@zeabur-oss/design-system/components/label"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

type Choice = "keep" | "move"

/** The last dry run. The drawer closes for its terminal, and opens once more as it was. */
const tried = store<{ node: string; options: DrainOptions } | undefined>(undefined)

function triedOn(node: string): DrainOptions | undefined {
  const last = tried.get()
  return last?.node === node ? last.options : undefined
}

/** What is chosen in the drawer, at first what the last dry run of `node` had. */
function useChoices(node: string, start: Choice) {
  const before = triedOn(node)
  const [choice, setChoice] = useState<Choice>(before ? "move" : start)
  const [options, setOptions] = useState<DrainOptions>(before ?? defaultDrain)
  useEffect(() => {
    if (triedOn(node)) tried.set(undefined)
  }, [node])
  return { choice, setChoice, options, setOptions }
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
  // The terminal says itself why it can't be read.
  if (!admin || tools.data?.available === false)
    return { pending: false, reason: t("maint.move.noTerminal") }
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
  const { choice, setChoice, options, setOptions } = useChoices(node.name, start)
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
        <div className="flex flex-wrap items-center justify-end gap-2">
          <Button variant="ghost" onClick={onClose}>
            {t("plan.cancel")}
          </Button>
          {moving ? (
            <MoveButtons
              node={node.name}
              blocked={blocked}
              options={options}
              onDryRun={dryRun}
              onMove={() => move(true)}
            />
          ) : (
            <Button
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
            <OnServer node={node.name} options={options} onChange={setOptions} />
            <DrainCommand
              node={node}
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
  node,
  blocked,
  options,
  onDryRun,
  onMove,
}: {
  node: string
  blocked: boolean
  options: DrainOptions
  onDryRun: () => void
  onMove: () => void
}) {
  const t = useT()
  const drain = useQuery(nodeDrainQuery(node))
  const refused = !blocked && needsPermission(drain.data?.services ?? [], options)
  return (
    <>
      {refused ? (
        <p
          id="move-refused"
          className="order-first mr-auto type-meta text-secondary max-sm:w-full max-sm:text-right"
        >
          {t("maint.move.allowFirst")}
        </p>
      ) : null}
      <Button variant="secondary" disabled={blocked} onClick={onDryRun}>
        {t("maint.dryRun")}
      </Button>
      <Button
        disabled={blocked || !drain.data || refused || !validTimeout(options.timeout)}
        aria-describedby={refused ? "move-refused" : undefined}
        onClick={onMove}
      >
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
    <Card>
      <ListRow
        as="div"
        leading={<StatusDot health="warn" />}
        title={t(unread ? "maint.warn.serversNotChecked" : "maint.off")}
        description={<p className="text-pretty text-secondary">{text}</p>}
      />
    </Card>
  )
}

export const SERVICES_SHOWN = 5

export const nameOf = ({ workload: w }: Schemas.DrainedService) => `${w.namespace}/${w.name}`

/** The services a move touches: first those with something to know before it, then the others. */
function OnServer({
  node,
  options,
  onChange,
}: {
  node: string
  options: DrainOptions
  onChange: (options: DrainOptions) => void
}) {
  const t = useT()
  const drain = useQuery(nodeDrainQuery(node))
  const services = drain.data?.services ?? []
  const told = services.filter(
    (s) => s.localDisks.length + s.budgets.length + s.conflictingBudgets.length > 0,
  )
  const scratch = services.filter(({ emptyDir }) => emptyDir)
  const single = services.filter(unmanaged)
  const named = new Set([...told, ...scratch, ...single])
  const others = services.filter((s) => !named.has(s))
  return (
    <Section level={3} title={t("maint.affects")}>
      {drain.isPending ? (
        <LoadingRows label={t("maint.checking")} rows={3} />
      ) : isUnread(drain) ? (
        <Problem error={drain.error} />
      ) : (
        <>
          <Card>
            <FoldedRows
              items={told}
              limit={SERVICES_SHOWN}
              keyOf={({ workload: w }) => `${w.namespace}/${w.kind}/${w.name}`}
            >
              {(service) => (
                <ListRow
                  leading={<StatusDot health="warn" />}
                  title={<Name of={service.workload} />}
                  description={<Facts node={node} service={service} />}
                />
              )}
            </FoldedRows>
            <Deletion
              services={scratch}
              title={t("maint.scratch", scratch.length)}
              why={t("maint.scratch.why")}
              label={t("maint.scratch.delete")}
              allowed={options.deleteEmptydirData}
              onAllow={(on) => onChange({ ...options, deleteEmptydirData: on })}
            />
            <Deletion
              services={single}
              title={t("maint.unmanaged", single.length)}
              why={t("maint.unmanaged.why", single.length)}
              label={t("maint.unmanaged.delete", single.length)}
              allowed={options.force}
              onAllow={(on) => onChange({ ...options, force: on })}
            />
            {others.length > 0 ? (
              <ListRow
                as="div"
                leading={<StatusDot health="idle" />}
                title={t("maint.others", others.length)}
                description={<FoldedNames names={others.map(nameOf)} shown={0} />}
              />
            ) : null}
            {services.length === 0 && drain.data.errors.length === 0 ? (
              <EmptyLine>{t("maint.affects.none")}</EmptyLine>
            ) : null}
          </Card>
          <UnreadKinds errors={drain.data.errors} />
        </>
      )}
    </Section>
  )
}

/** What a move deletes for good from `services`, and whether it may. */
function Deletion({
  services,
  title,
  why,
  label,
  allowed,
  onAllow,
}: {
  services: Schemas.DrainedService[]
  title: string
  why: string
  label: string
  allowed: boolean
  onAllow: (on: boolean) => void
}) {
  const id = useId()
  if (services.length === 0) return null
  return (
    <ListRow
      as="div"
      leading={<StatusDot health="warn" />}
      title={title}
      description={
        <div className="flex min-w-0 flex-col gap-0.5">
          <p className="text-pretty text-secondary">{why}</p>
          <FoldedNames names={services.map(nameOf)} />
          <div className="mt-1 flex items-start gap-2">
            <Checkbox id={id} checked={allowed} onCheckedChange={(on) => onAllow(on === true)} />
            <Label htmlFor={id}>{label}</Label>
          </div>
        </div>
      }
    />
  )
}

export const Name = ({ of }: { of: Schemas.NodeWorkload }) => (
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
    service.conflictingBudgets.length > 0 &&
      t("maint.fact.conflictingBudgets", service.conflictingBudgets),
  ].filter((fact) => fact !== false)
  return facts.map((fact) => (
    <p key={fact} className="text-pretty text-secondary">
      {fact}
    </p>
  ))
}

function DrainCommand({
  node,
  options,
  onChange,
  onFill,
}: {
  node: Schemas.NodeView
  options: DrainOptions
  onChange: (options: DrainOptions) => void
  onFill: () => void
}) {
  const t = useT()
  const timeoutOk = validTimeout(options.timeout)
  return (
    <Collapsible>
      <Section
        level={3}
        title={t("maint.command")}
        action={<CollapsibleTrigger>{t("maint.options")}</CollapsibleTrigger>}
      >
        <Command text={drainCommand(node.name, options)} />
        <p className="type-meta text-pretty text-secondary">
          {t("maint.dryRun.hint", node.cordoned)}
        </p>
        <CollapsibleContent>
          <div className="flex flex-col gap-4">
            <div className="flex items-start gap-2">
              <Checkbox
                id="drain-daemonsets"
                checked={options.ignoreDaemonsets}
                onCheckedChange={(on) => onChange({ ...options, ignoreDaemonsets: on === true })}
              />
              <div className="flex flex-col gap-0.5">
                <Label htmlFor="drain-daemonsets">{t("maint.drain.ignoreDaemonsets")}</Label>
                <code className="type-meta text-secondary" translate="no">
                  --ignore-daemonsets
                </code>
              </div>
            </div>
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
              variant="secondary"
              className="self-start"
              disabled={!timeoutOk}
              onClick={onFill}
            >
              {t("maint.drain.open")}
            </Button>
          </div>
        </CollapsibleContent>
      </Section>
    </Collapsible>
  )
}
