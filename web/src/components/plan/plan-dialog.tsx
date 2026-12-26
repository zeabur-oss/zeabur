import { useQuery } from "@tanstack/react-query"
import { useNavigate } from "@tanstack/react-router"
import { Fragment, useEffect, useEffectEvent, useRef, useState, type ReactNode } from "react"
import { createPortal } from "react-dom"
import ArrowsClockwiseIcon from "~icons/ph/arrows-clockwise"
import CaretLeftIcon from "~icons/ph/caret-left"
import CaretRightIcon from "~icons/ph/caret-right"
import WarningFillIcon from "~icons/ph/warning-fill"
import XIcon from "~icons/ph/x"

import { toProblem, type Problem as ProblemBody, type Schemas } from "@/api/client"
import { namespaceQuery, projectQuery } from "@/api/queries"
import { LoadingRows } from "@/components/page"
import {
  actionOf,
  claimDataSaid,
  describe,
  sayLeft,
  undoTitle,
  type CommandChange,
  type Description,
  type StartOf,
} from "@/components/plan/describe"
import { bounded, type MountsOf } from "@/components/plan/groups"
import { ChangedFields } from "@/components/plan/changed-fields"
import { PlanGroups } from "@/components/plan/groups-view"
import { KubeWarnings, warnedObject } from "@/components/plan/kube-warnings"
import { uninterrupted } from "@/components/plan/restart"
import { carryOut } from "@/components/plan/outcome"
import type { PlanAsk } from "@/components/plan/planner"
import type { Open } from "@/components/plan/shell"
import { DescribeYaml } from "@/components/describe-yaml"
import { plannedObjects } from "@/components/plan/planned-objects"
import { DataLosses, PlanPreview } from "@/components/plan/preview"
import { OwnedChoice, useOwnedPlan } from "@/components/plan/owned-choice"
import { deletesService } from "@/model/owned-choice"
import { ProjectDeletion } from "@/components/plan/project-deletion"
import { changedSince, type Reviewed } from "@/components/plan/replan"
import { RefusedAgain, UncertainNow } from "@/components/plan/stopped"
import { StatusDot } from "@/components/status"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Label } from "@zeabur-oss/design-system/components/label"
import { DiffBlock } from "@/components/yaml"
import { useI18n, useT, writeSentence, type Translate } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { cn } from "@/lib/utils"
import { toolNotes, type Skipped, type ToolNote } from "@/model/managed"
import { startDiff } from "@/model/start-command"
import { generatedSecrets } from "@/model/app-templates"
import { destinationOf } from "@/model/destination"
import { leftOf } from "@/model/effects"
import { aroundName, awaitsName, typedName } from "@/model/typed-name"
import { portName } from "@/model/public-ports"
import { projectDeletionOf } from "@/model/project-deletion"
import { undoOf, type PodsOf } from "@/model/undo"
import type { Health } from "@/model/service"
import { GroupRow } from "@/components/group"

/** A sentence, and the full names behind its "and N more". */
interface Said {
  text: string
  names?: string[]
  /** A plan line's dot; warn when left out. */
  health?: Health
}

interface PlanProps {
  open: Open
  onClose: () => void
  /** After the apply starts; `onClose` when left out. */
  onConfirmed?: () => void
  reopen: (ask: PlanAsk, reviewed?: Reviewed) => void
  onRefused?: (problem: ProblemBody) => void
}

/** What the review says. A form that says it in rows, and a project's deletion, have a sentence
 * under the title in place of the plan's own risk and list. */
function sayPlan(
  t: Translate,
  ask: PlanAsk,
  plan: Schemas.Plan,
  { podsOf, mountsOf, startOf }: ReturnType<typeof useServicesNow>,
) {
  const description = describe(t, ask, plan, podsOf, mountsOf, startOf)
  const deletion = projectDeletionOf(plan.warnings)
  const intro = ask.summary?.rows
    ? ask.summary.lines.join(t("common.gap"))
    : deletion && t("deletion.intro")
  if (!intro) return { description }
  const { action } = ask.summary ?? description
  const brief: Description = {
    lines: [],
    more: {},
    commands: {},
    action,
    said: [],
    listsRemovals: false,
  }
  return { intro, deletion, description: brief }
}

/** Why the cluster refused the plan, and the way to the field in the YAML it names. */
function RefusedPlan({
  where,
  onShow,
  children,
}: {
  where?: string
  onShow: () => void
  /** The refusal. */
  children: ReactNode
}) {
  const t = useT()
  return (
    <div className="flex flex-col gap-3">
      {where ? <p className="type-meta text-muted-foreground">{where}</p> : null}
      {children}
      {where ? (
        <div>
          <Button variant="outline" size="xs" onClick={onShow}>
            {t("create.showInYaml")}
          </Button>
        </div>
      ) : null}
    </div>
  )
}

/** The deleted claims whose data a warning speaks of. */
const warnedClaims = ({ warnings }: Schemas.PlanResponse) =>
  warnings.flatMap((w) => (w.type === "claimDataMayBeLost" ? [w.claim] : []))

/** The rows of the ask's own summary. */
function AskedRows({ ask, plan }: { ask: PlanAsk; plan: Schemas.PlanResponse }) {
  const asked = ask.summary?.rows ?? []
  const rows = typeof asked === "function" ? (plan.preview ? asked(plan.preview) : []) : asked
  if (rows.length === 0) return null
  return (
    <Card variant="list">
      {rows.map(({ title, hint }) => (
        <GroupRow key={title} title={title} sub={hint} />
      ))}
    </Card>
  )
}

function PlanSays({
  project,
  ask,
  plan,
  description,
  brief,
  grouped,
}: {
  project: string
  ask: PlanAsk
  plan: Schemas.PlanResponse
  description: Description
  /** The rows, the data it loses and the warnings say it all. */
  brief: boolean
  grouped: boolean
}) {
  if (!brief)
    return (
      <PlanBody
        project={project}
        plan={plan}
        skipped={ask.skipped}
        notes={ask.notes}
        description={description}
        alerted={!grouped && !description.risk && plan.risk.level === "high"}
      />
    )
  const losses = <DataLosses preview={plan.preview} warnedClaims={warnedClaims(plan)} />
  const first = losesData(plan)
  return (
    <div className="flex flex-col gap-4 empty:hidden">
      {first ? losses : null}
      <AskedRows ask={ask} plan={plan} />
      {first ? null : losses}
      <Warnings project={project} plan={plan} skipped={ask.skipped} />
    </div>
  )
}

/** `left` is unknown until the plan is read. */
const leftTitle = (t: Translate, left = 0) =>
  left > 0 ? t("effects.leftTitle", left) : t("effects.review")

/** The plan of an ask. After an apply that stopped, the ask says only what is left, and is
 * `finished` when nothing is. */
function useAskedPlan(project: string, given: PlanAsk) {
  const t = useT()
  const owned = useOwnedPlan(project, given)
  const { ask, plan } = owned
  const left = ask.resume && plan.data ? leftOf(plan.data) : undefined
  return {
    ...owned,
    ask: left ? { ...ask, summary: sayLeft(t, left) } : ask,
    title: ask.resume ? leftTitle(t, left?.length) : ask.title,
    finished: left?.length === 0,
  }
}

/** The changes that undo what an apply of `ask` wrote. There are none for the rest of an apply
 * that stopped: what it wrote before would stay. */
function undoAsk(
  t: Translate,
  ask: PlanAsk,
  plan: Schemas.PlanResponse,
  applied: Schemas.Applied[],
) {
  const changes = ask.resume ? undefined : undoOf(ask.changes, plan, applied)
  return changes ? { changes, title: undoTitle(t, changes, ask.changes) } : undefined
}

/** What the review reads of the project's services as the page has them, before the change. */
function useServicesNow(project: string) {
  const services = useQuery({ ...projectQuery(project), enabled: false }).data?.services
  const serviceOf = (workload: Schemas.WorkloadRef) =>
    services?.find((s) => s.kind === workload.kind && s.name === workload.name)
  const podsOf: PodsOf = (workload) => serviceOf(workload)?.replicas ?? undefined
  const mountsOf: MountsOf = (workload) =>
    (serviceOf(workload)?.containers ?? []).flatMap((c) =>
      c.mounts.filter((m) => m.category === "persistent").map((m) => m.mountPath),
    )
  const startOf: StartOf = (workload, container) =>
    serviceOf(workload)?.containers.find((c) => !c.init && (!container || c.name === container))
      ?.startCommand ?? undefined
  return { podsOf, mountsOf, startOf }
}

function useConfirm(
  { open, onClose, onConfirmed, reopen }: PlanProps,
  { ask, plan, finished }: ReturnType<typeof useAskedPlan>,
) {
  const { project, onApplied, hooks } = open
  const t = useT()
  const { locale } = useI18n()
  const navigate = useNavigate()
  return () => {
    const reviewed = plan.data
    if (!reviewed) return
    if (finished) {
      onApplied?.()
      onClose()
      return
    }
    void carryOut({
      project,
      plan: reviewed,
      // A later “Review again” always waits for confirmation.
      ask: ask.restartIfUninterrupted ? { ...ask, restartIfUninterrupted: false } : ask,
      t,
      locale,
      view: ask.view ?? destinationOf(project, ask.changes, reviewed, ask.service),
      undo: (applied) => undoAsk(t, ask, reviewed, applied),
      navigate: (href) => void navigate({ href }),
      reopen,
      onApplied,
      hooks,
    })
    hooks?.onConfirmed?.()
    ;(onConfirmed ?? onClose)()
  }
}

/** The plan of an ask: what it says, and its buttons. */
function usePlan(props: PlanProps, bare = false) {
  const { open, onClose, onRefused } = props
  const { project, ask: given, reviewed, uncertain } = open
  const t = useT()
  const asked = useAskedPlan(project, given)
  const { ask, plan, title } = asked
  const confirm = useConfirm(props, asked)
  const now = useServicesNow(project)
  const level = plan.data?.risk.level
  const { intro, deletion, description } = plan.data ? sayPlan(t, ask, plan.data, now) : {}
  const grouped = !!description?.facts
  const light = level === "low" && !grouped
  const confirmation = useConfirmation(project, ask, plan.data)

  const cancel = () => {
    if (plan.isError) onRefused?.(toProblem(plan.error))
    onClose()
  }
  const ready = plan.isSuccess && !plan.isFetching && description

  const immediate = useImmediateRestart(asked, props, confirmation.missing, confirm)
  const conclusion = ready ? (
    <Conclusion
      replanned={sinceReviewed(ask, plan.data, reviewed, uncertain)}
      description={description}
      high={level === "high"}
      grouped={grouped}
      bare={bare}
    />
  ) : null
  const content = (
    <>
      <ReviewBody
        asked={asked}
        props={props}
        cancel={cancel}
        light={light}
        description={description}
        brief={!!intro}
      />
      <PlanOptions asked={asked} props={props} deletion={deletion} />
      {plan.data ? confirmation.field(plan.data) : null}
    </>
  )
  const action = (
    <ApplyButton
      plan={plan}
      high={confirmation.high}
      unconfirmed={confirmation.missing}
      label={description?.action ?? actionOf(t, ask)}
      onClick={confirm}
    />
  )
  return { immediate, compact: light || !!intro, title, intro, cancel, conclusion, content, action }
}

function PlanOptions({
  asked,
  props,
  deletion,
}: {
  asked: ReturnType<typeof useAskedPlan>
  props: PlanProps
  deletion: ReturnType<typeof projectDeletionOf>
}) {
  const { ask, plan, offered, choose } = asked
  const {
    open: { project },
    reopen,
    onClose,
  } = props
  const navigate = useNavigate()
  return (
    <>
      <OwnedChoice
        service={deletesService(ask.changes)}
        offered={offered}
        disabled={plan.isFetching}
        onChoose={choose}
      />
      {plan.data && !plan.isFetching ? (
        <>
          <Readers
            project={project}
            ask={ask}
            plan={plan.data}
            reopen={reopen}
            go={(href) => {
              onClose()
              void navigate({ href })
            }}
          />
          <ChangedFields ask={ask} plan={plan.data} reopen={reopen} />
          {deletion ? (
            <ProjectDeletion project={project} deletion={deletion} reopen={reopen} />
          ) : null}
        </>
      ) : null}
    </>
  )
}

function ReviewBody({
  asked,
  props,
  cancel,
  light,
  description,
  brief,
}: {
  asked: ReturnType<typeof useAskedPlan>
  props: PlanProps
  cancel: () => void
  light: boolean
  description?: Description
  brief: boolean
}) {
  const t = useT()
  const { ask, plan } = asked
  const {
    open: { project, uncertain },
    reopen,
  } = props
  if (plan.isPending || plan.isFetching)
    return <LoadingRows label={t("plan.planning")} rows={light ? 1 : 3} />
  if (plan.isError) {
    const at = toProblem(plan.error).at
    const where = at ? props.open.hooks?.where?.(at) : undefined
    return (
      <RefusedPlan where={where} onShow={cancel}>
        <RefusedAgain uncertain={uncertain} error={plan.error} ask={ask} reopen={reopen} />
      </RefusedPlan>
    )
  }
  if (!description) return null
  return (
    <PlanSays
      project={project}
      ask={ask}
      plan={plan.data}
      description={description}
      brief={brief}
      grouped={!!description.facts}
    />
  )
}

/** Whether the plan loses data that is more than scratch space. */
const losesData = ({ preview }: Schemas.PlanResponse) =>
  preview?.dataLoss.some((loss) => loss.kind !== "emptyDir") ?? false

/** Whether it loses data and the ask, with a summary of its own, has no tick for it. */
const losesUnsaid = (ask: PlanAsk, plan?: Schemas.PlanResponse) =>
  !!ask.summary?.rows && !ask.tick && !!plan && losesData(plan)

/** What the person does before the plan can be applied: the ask's tick, else the name to type. An
 * ask with its own summary and no tick gets one when its plan loses data. */
function useConfirmation(project: string, ask: PlanAsk, plan?: Schemas.PlanResponse) {
  const t = useT()
  const [ticked, setTicked] = useState(false)
  const [typed, setTyped] = useState("")
  const unsaid = losesUnsaid(ask, plan)
  const high = unsaid || (!ask.summary?.rows && cutsOff(plan?.risk))
  const tick = unsaid ? () => t("plan.loss.understood") : ask.tick
  if (tick)
    return {
      high,
      missing: !ticked,
      field: (plan: Schemas.PlanResponse) => (
        <label className="mt-4 flex items-start gap-2.5 type-body text-main">
          <Checkbox checked={ticked} onCheckedChange={(on) => setTicked(on === true)} />
          {tick(keepsData(plan))}
        </label>
      ),
    }
  const name = typedName(ask.changes, project)
  return {
    high,
    missing: awaitsName(ask.changes, typed, project),
    field: () =>
      name === undefined ? null : <TypeName name={name} typed={typed} onType={setTyped} />,
  }
}

/** The name to type before a change that cannot be undone. */
function TypeName({
  name,
  typed,
  onType,
}: {
  name: string
  typed: string
  onType: (typed: string) => void
}) {
  const input = useRef<HTMLInputElement>(null)
  return (
    <div className="mt-4 flex flex-col gap-2">
      <TypeNameLabel
        name={name}
        onFill={() => {
          onType(name)
          input.current?.focus()
        }}
      />
      <Input
        ref={input}
        id="plan-typed-name"
        value={typed}
        onChange={(event) => onType(event.target.value)}
        autoComplete="off"
        spellCheck={false}
        translate="no"
      />
    </div>
  )
}

/** Whether the data of every disk the plan deletes stays in the cluster. */
const keepsData = ({ warnings }: Schemas.PlanResponse) => {
  const claims = warnings.filter((w) => w.type === "claimDataMayBeLost")
  return claims.length > 0 && claims.every((w) => w.reclaimPolicy === "Retain")
}

/** Whether the plan deletes or shuts something off, not only writes an edited YAML as it is. */
const cutsOff = (risk?: Schemas.Risk) =>
  risk?.level === "high" && risk.reasons.some(({ reason }) => reason !== "yamlEdit")

/** The plan's apply button; none for a plan the cluster refused. */
function ApplyButton({
  plan,
  high,
  unconfirmed,
  label,
  onClick,
}: {
  plan: { data?: unknown; isError: boolean; isFetching: boolean }
  high: boolean
  unconfirmed: boolean
  label: string
  onClick: () => void
}) {
  if (plan.isError) return null
  return (
    <Button
      size="sm"
      variant={high ? "destructive" : "default"}
      disabled={!plan.data || plan.isFetching || unconfirmed}
      onClick={onClick}
    >
      {label}
    </Button>
  )
}

function useImmediateRestart(
  { ask, plan }: ReturnType<typeof useAskedPlan>,
  { open }: PlanProps,
  missing: boolean,
  confirm: () => void,
) {
  const ready =
    plan.isSuccess &&
    !plan.isFetching &&
    !missing &&
    !open.reviewed &&
    uninterrupted(ask, plan.data)
  const started = useRef(false)
  const apply = useEffectEvent(confirm)
  useEffect(() => {
    if (!ready || started.current) return
    started.current = true
    apply()
  }, [ready])
  return ready
}

export function PlanDialog(props: PlanProps) {
  const t = useT()
  const { immediate, compact, title, intro, cancel, conclusion, content, action } = usePlan(props)
  if (immediate) return null
  const { first } = props.open.ask
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : cancel())}>
      <DialogContent variant={compact ? "compact" : "wide"}>
        <div className="flex items-center gap-2 border-b px-5 py-3">
          <div className="min-w-0 flex-1 break-words">
            <DialogTitle>{title}</DialogTitle>
            {intro ? <DialogDescription>{intro}</DialogDescription> : null}
          </div>
          <DialogClose
            render={<Button variant="ghost" size="icon-sm" aria-label={t("common.close")} />}
          >
            <XIcon aria-hidden="true" />
          </DialogClose>
        </div>
        {conclusion}
        <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">{content}</div>
        <div className="flex flex-wrap items-center gap-2 border-t px-5 py-3">
          <span className="ml-auto flex items-center gap-2">
            <Button variant="ghost" size="sm" onClick={cancel}>
              {t("plan.cancel")}
            </Button>
            {first ? (
              <Button variant="outline" size="sm" onClick={first.onClick}>
                {first.label}
              </Button>
            ) : null}
            {action}
          </span>
        </div>
      </DialogContent>
    </Dialog>
  )
}

/** The plan as the second step of a drawer: its body here, its buttons in the drawer's footer.
 * Back returns to the form. */
export function PlanStep({ footer, ...props }: PlanProps & { footer: HTMLElement | null }) {
  const t = useT()
  const { cancel, conclusion, content, action } = usePlan(props, true)
  return (
    <div className="flex flex-col gap-4">
      {conclusion}
      {content}
      {footer
        ? createPortal(
            <div className="flex w-full flex-wrap items-center gap-2">
              <Button variant="outline" size="sm" onClick={cancel}>
                <CaretLeftIcon aria-hidden="true" data-icon="inline-start" />
                {t("plan.back")}
              </Button>
              <span className="ml-auto">{action}</span>
            </div>,
            footer,
          )
        : null}
    </div>
  )
}

/** What stays in view above the scrolling body: what the plan puts at risk and, for many changes,
 * the summary and its cost. */
function Conclusion({
  replanned,
  description,
  high,
  grouped,
  bare,
}: {
  replanned?: ReactNode
  description: Description
  high: boolean
  grouped: boolean
  /** Inside a drawer's body, without the dialog's band. */
  bare?: boolean
}) {
  const t = useT()
  const risk = description.risk ?? (high && grouped ? description.consequence : undefined)
  if (!replanned && !risk && !grouped) return null
  return (
    <div className={cn("flex flex-col gap-3", !bare && "border-b px-5 py-3")}>
      {replanned}
      {risk ? (
        <Alert variant="warn" role="note">
          <WarningFillIcon aria-hidden="true" />
          <AlertDescription>
            <Line said={{ text: risk, names: description.more[risk] }} />
          </AlertDescription>
        </Alert>
      ) : null}
      {description.facts ? (
        <p className="text-sm">
          {description.facts.map((fact, i) => (
            <span
              key={fact.text}
              className={cn(
                fact.tone === "warn" && "text-warn-strong",
                fact.tone === "ok" && "text-ok-strong",
              )}
            >
              {i > 0 ? t("common.sep") : null}
              {fact.text}
            </span>
          ))}
        </p>
      ) : null}
      {grouped && description.cost ? (
        <p className="text-sm text-muted-foreground">{description.cost}</p>
      ) : null}
    </div>
  )
}

/** What a plan made after an apply that did not finish says about the one reviewed before it. */
function sinceReviewed(
  ask: PlanAsk,
  plan: Reviewed,
  reviewed?: Reviewed,
  uncertain?: Schemas.AppliedObject,
) {
  if (!reviewed) return null
  if (uncertain) return <UncertainNow uncertain={uncertain} reviewed={reviewed} plan={plan} />
  return ask.resume ? null : <Replanned reviewed={reviewed} plan={plan} />
}

/** The plan made again after an apply was refused because the project moved on: what it writes
 * now that it did not, and what it no longer writes. */
function Replanned({ reviewed, plan }: { reviewed: Reviewed; plan: Reviewed }) {
  const t = useT()
  const { added, dropped } = changedSince(t, reviewed, plan)
  return (
    <Alert variant="info" role="status">
      <ArrowsClockwiseIcon aria-hidden="true" />
      <AlertDescription>
        <p>{t("plan.replanned")}</p>
        {added.length > 0 ? (
          <Line said={namedText(t, added, (list) => t("plan.replannedAdded", list))} />
        ) : null}
        {dropped.length > 0 ? (
          <Line said={namedText(t, dropped, (list) => t("plan.replannedDropped", list))} />
        ) : null}
      </AlertDescription>
    </Alert>
  )
}

/** A sentence; when it names only some, Show all lists the rest. */
function Line({ said, className }: { said: Said; className?: string }) {
  const t = useT()
  if (!said.names) return <p className={className}>{said.text}</p>
  return (
    <div className={className}>
      <Collapsible>
        <p>{said.text}</p>
        <CollapsibleTrigger variant="disclosure" className="mt-1">
          <CaretRightIcon aria-hidden="true" />
          {t("plan.showAll", said.names.length)}
        </CollapsibleTrigger>
        <CollapsibleContent>
          <p className="pt-1 font-mono text-xs break-words" translate="no">
            {said.names.join(t("common.sep"))}
          </p>
        </CollapsibleContent>
      </Collapsible>
    </div>
  )
}

/** What a container starts now and after the change. */
function CommandDiff({ change }: { change?: CommandChange }) {
  const t = useT()
  if (!change) return null
  const lines = startDiff(
    change.before,
    change.after,
    (field, words) => t(`start.${field}`) + t("common.colon") + words,
  )
  return lines.length > 0 ? <DiffBlock label={t("start.title")} lines={lines} wrap /> : null
}

/** The services a data change leaves on old values: restart them in the same plan, or, for one,
 * open its setting that restarts it on the next change. */
function Readers({
  project,
  ask,
  plan,
  reopen,
  go,
}: {
  project: string
  ask: PlanAsk
  plan: Schemas.PlanResponse
  reopen: (ask: PlanAsk) => void
  go: (href: string) => void
}) {
  const t = useT()
  const waiting = plan.warnings.flatMap((w) => (w.type === "restartNeeded" ? w.workloads : []))
  const [one] = waiting
  if (!one || ask.changes.some((c) => c.op === "restart")) return null
  const restarts = waiting.map((workload): Schemas.Change => ({
    op: "restart",
    workload,
  }))
  return (
    <div className="mt-3 flex flex-wrap items-center gap-2">
      <Button
        variant="outline"
        size="sm"
        onClick={() => reopen({ ...ask, changes: [...ask.changes, ...restarts] })}
      >
        {t("plan.alsoRestart", waiting.length)}
      </Button>
      {waiting.length === 1 ? (
        <Button
          variant="ghost"
          size="sm"
          onClick={() =>
            go(
              `/projects/${encodeURIComponent(project)}/services/${one.kind}/${encodeURIComponent(one.name)}?tab=settings#compute`,
            )
          }
        >
          {t("plan.restartByItself")}
        </Button>
      ) : null}
    </div>
  )
}

/** Warnings the plain sentences already say. */
const sentenced = new Set<Schemas.PlanWarning["type"]>([
  "restartNeeded",
  "reloaderRestarts",
  "configNotRolledBack",
  "debugContainerStays",
  "debugContainerReused",
  "toolsPod",
  "toolsPodReused",
])

/** Where the values the apply generates go, when the plan generates any. */
function generatedNote(t: Translate, plan: Schemas.PlanResponse) {
  const secrets = generatedSecrets(plan.objects)
  return secrets.length > 0 ? [t("plan.generated", t("common.list", secrets))] : []
}

/** A database open to the internet is worse than the other high risks. */
function alertVariant(warnings: Schemas.PlanWarning[]): "destructive" | "warn" {
  return warnings.some((w) => w.type === "publicPort" && w.dataStore) ? "destructive" : "warn"
}

/** What to know before applying: Zeabur's warnings, then Kubernetes's. */
function Warnings({
  project,
  plan,
  skipped,
}: {
  project: string
  plan: Schemas.PlanResponse
  skipped?: Skipped[]
}) {
  const t = useT()
  const warnings: Said[] = [
    ...warningsSaid(t, plan.warnings),
    ...(plan.gaps ?? []).flatMap((gap) => {
      const text = writeSentence(t, gap.message)
      return text ? [{ text }] : []
    }),
    ...toolNotes(plan, skipped).map((note) => noteText(t, note)),
  ]
  const warned = plan.objects.filter((o) => o.warnings?.length).map(warnedObject)
  const enforced = useQuery({ ...namespaceQuery(project), enabled: warned.length > 0 }).data
    ?.podSecurity
  if (warnings.length + warned.length === 0) return null
  return (
    <ul className="flex flex-col gap-1.5" aria-label={t("plan.warnings")}>
      {warnings.map((warning) => (
        <li key={warning.text} className="flex items-start gap-2 text-sm">
          <StatusDot health={warning.health ?? "warn"} className="mt-1.5" />
          <Line said={warning} className="min-w-0" />
        </li>
      ))}
      <KubeWarnings objects={warned} enforced={enforced ?? undefined} />
    </ul>
  )
}

/** What the plan does, a line for each change. */
function Sentences({
  description: { lines, more, commands, consequence },
  alerted,
  warnings,
}: {
  description: Description
  alerted: boolean
  warnings: Schemas.PlanWarning[]
}) {
  const t = useT()
  const [first, ...rest] = lines
  if (!first) return null
  return (
    <>
      {alerted ? (
        <Alert variant={alertVariant(warnings)} role="note">
          <WarningFillIcon aria-hidden="true" />
          <AlertDescription>
            {first}
            {consequence ? t("common.gap") + consequence : null}
          </AlertDescription>
        </Alert>
      ) : (
        <Line said={{ text: first, names: more[first] }} className="text-sm" />
      )}
      <CommandDiff change={commands[first]} />
      {rest.map((line) => (
        <Fragment key={line}>
          <Line
            said={{ text: line, names: more[line] }}
            className="text-sm text-muted-foreground"
          />
          <CommandDiff change={commands[line]} />
        </Fragment>
      ))}
    </>
  )
}

function PlanBody({
  project,
  plan,
  skipped,
  notes = [],
  description,
  alerted,
}: {
  project: string
  plan: Schemas.PlanResponse
  skipped?: Skipped[]
  notes?: string[]
  description: Description
  /** The first line goes in a warning callout with the consequence. */
  alerted: boolean
}) {
  const t = useT()
  const grouped = !!description.facts
  const described = (
    <>
      <Sentences description={description} alerted={alerted} warnings={plan.warnings} />
      {[...notes, ...generatedNote(t, plan)].map((note) => (
        <p key={note} className="text-sm text-muted-foreground">
          {note}
        </p>
      ))}
      {!grouped && description.cost ? (
        <p className="text-sm text-muted-foreground">{description.cost}</p>
      ) : null}
      <PlanPreview
        preview={plan.preview}
        warnedClaims={warnedClaims(plan)}
        said={description.said}
        rollouts={!description.outcomes}
        removals={description.listsRemovals}
        saidIn={description.lines}
      />
      <Warnings project={project} plan={plan} skipped={skipped} />
      {grouped ? <PlanGroups edits={description.edits} outcomes={description.outcomes} /> : null}
    </>
  )
  const yaml = plannedObjects(plan.objects)
  // A person who wrote YAML reviews the lines that change, not a description of them.
  if (plan.risk.reasons.some(({ reason }) => reason === "yamlEdit"))
    return (
      <div className="flex flex-col gap-3">
        {described}
        {yaml}
      </div>
    )
  return <DescribeYaml describe={described} yaml={yaml} />
}

/** "Type <name> to confirm", where the name is a button that types it. */
function TypeNameLabel({ name, onFill }: { name: string; onFill: () => void }) {
  const t = useT()
  const [before, after] = aroundName((n) => t("plan.typeName", n))
  return (
    <Label htmlFor="plan-typed-name" className="block">
      {before}
      <button
        type="button"
        translate="no"
        title={t("plan.fillName")}
        className="cursor-pointer font-mono text-foreground underline decoration-dotted underline-offset-2 hover:decoration-solid"
        onClick={onFill}
      >
        {name}
      </button>
      {after}
    </Label>
  )
}

/** A sentence over a bounded list of names. */
function namedText(t: Translate, names: string[], sentence: (list: string) => string): Said {
  const { text, rest } = bounded(t, names)
  return { text: sentence(text), names: rest.length > 0 ? names : undefined }
}

function noteText(t: Translate, note: ToolNote): Said {
  const when = t("plan.when", note.tool)
  return note.kind === "skipped"
    ? namedText(t, note.names, (names) =>
        t("plan.toolSkipped", names, note.names.length, note.tool, when),
      )
    : { text: t("plan.toolPutBack", when, note.paths.join(", "), note.object) }
}

function names(t: Translate, workloads: Schemas.WorkloadRef[]): string {
  return bounded(
    t,
    workloads.map((w) => w.name),
  ).text
}

/** The warnings the plain sentences do not say; a project's deletion has its own section. */
function warningsSaid(t: Translate, warnings: Schemas.PlanWarning[]): Said[] {
  return warnings.flatMap((w): Said[] => {
    if (sentenced.has(w.type) || w.type === "deletesProject") return []
    if (w.type === "removesFinalizers")
      return [
        namedText(
          t,
          w.objects.map((o) => `${kindName(t, o.kind)} ${o.name} (${o.finalizers.join(", ")})`),
          (list) => t("warn.removesFinalizers", list),
        ),
        ...(w.objects.some((o) => o.thirdParty)
          ? [{ text: t("warn.cleanupSkipped"), health: "fail" as const }]
          : []),
        ...(w.objects.some((o) => o.kubernetes)
          ? [{ text: t("warn.kubernetesFinalizers"), health: "fail" as const }]
          : []),
      ]
    if (w.type === "recreated")
      return [
        namedText(
          t,
          w.objects.map((o) => `${kindName(t, o.kind)} ${o.name}`),
          (list) => t("warn.recreated", list, w.tool),
        ),
      ]
    return [warningText(t, w)]
  })
}

type WorkloadsWarning = Extract<
  Schemas.PlanWarning,
  { type: "restartNeeded" | "reloaderRestarts" | "stillUsed" }
>

const workloadCodes = new Set<string>(["restartNeeded", "reloaderRestarts", "stillUsed"])

function workloadsText(t: Translate, warning: WorkloadsWarning): Said {
  const all = warning.workloads.map((w) => w.name)
  const cut = bounded(t, all).rest.length > 0
  return { text: warningSentence(t, warning), names: cut ? all : undefined }
}

type UnreadWarning = Extract<
  Schemas.PlanWarning,
  { type: "nodeCapacityUnknown" | "networkPolicyUnknown" }
>

/** Part of the plan was not decided, because what decides it could not be read. */
const isUnread = (warning: Schemas.PlanWarning): warning is UnreadWarning =>
  warning.type === "nodeCapacityUnknown" || warning.type === "networkPolicyUnknown"

function warningText(
  t: Translate,
  warning: Exclude<
    Schemas.PlanWarning,
    { type: "recreated" | "deletesProject" | "removesFinalizers" }
  >,
): Said {
  if (workloadCodes.has(warning.type)) return workloadsText(t, warning as WorkloadsWarning)
  if (isUnread(warning)) return { text: t(`warn.${warning.type}`), health: "warn" }
  switch (warning.type) {
    case "deletesDependents":
      return namedText(
        t,
        warning.dependents.map((d) => `${kindName(t, d.kind)} ${d.name}`),
        (list) => t("warn.deletesDependents", warning.target.name, list),
      )
    case "deletesOwned":
      return namedText(
        t,
        warning.objects.map((o) => `${kindName(t, o.kind)} ${o.name}`),
        (list) => t("warn.deletesOwned", warning.target.name, list),
      )
    case "stays":
      return { text: staysSentence(t, warning), health: "idle" }
    case "claimDataMayBeLost": {
      const said = claimDataSaid(t, warning)
      return { text: said.text, health: said.kept ? "warn" : "fail" }
    }
    case "rightsMissing":
      return namedText(
        t,
        warning.rights.map((r) => `${r.verb} ${r.group ? `${r.resource}.${r.group}` : r.resource}`),
        (list) => t("warn.rightsMissing", list),
      )
    default:
      return { text: warningSentence(t, warning), health: healthOf(warning) }
  }
}

function healthOf(warning: Schemas.PlanWarning): Said["health"] {
  switch (warning.type) {
    case "httpsCertificate":
      return "ok"
    case "taskImageCopied":
      return "idle"
    case "publicPort":
      return warning.health
    case "publicPortBlocked":
      return "fail"
    default:
      return undefined
  }
}

function staysSentence(
  t: Translate,
  warning: Extract<Schemas.PlanWarning, { type: "stays" }>,
): string {
  const object = `${kindName(t, warning.object.kind)} ${warning.object.name}`
  const owner = warning.owner ? `${kindName(t, warning.owner.kind)} ${warning.owner.name}` : ""
  const users = [
    ...(warning.workloads ?? []).map((w) => w.name),
    ...(warning.pods ?? []).map((pod) => `${kindName(t, "Pod")} ${pod}`),
  ]
  const sentences: Record<Schemas.KeptReason, () => string> = {
    shared: () => t("warn.staysShared", object, bounded(t, users).text),
    routesElsewhere: () => t("warn.staysRoute", object),
    controlled: () => t("warn.staysControlled", object, owner),
    managed: () => t("warn.staysManaged", object, warning.tool ?? ""),
    notSelected: () => t("warn.staysNotSelected", object),
    usedByDatabase: () => t("warn.staysDatabase", object, warning.database ?? ""),
    usedByRoute: () => t("warn.staysRouteUses", object, owner),
  }
  return sentences[warning.reason]()
}

function warningSentence(
  t: Translate,
  warning: Exclude<
    Schemas.PlanWarning,
    {
      type:
        | "deletesDependents"
        | "deletesOwned"
        | "stays"
        | "rightsMissing"
        | "claimDataMayBeLost"
        | "recreated"
        | "deletesProject"
        | "removesFinalizers"
        | UnreadWarning["type"]
    }
  >,
): string {
  switch (warning.type) {
    case "restartNeeded":
      return t("warn.restartNeeded", names(t, warning.workloads))
    case "reloaderRestarts":
      return warning.confirmed
        ? t("warn.reloaderRestarts", names(t, warning.workloads))
        : t("warn.reloaderMayRestart", names(t, warning.workloads))
    case "someNodes":
      return t("warn.someNodes", warning.template, warning.others.join(", "), warning.selected)
    case "tlsHostChanged":
      return t("warn.tlsHostChanged", warning.hostname, warning.route)
    case "httpsCertificate":
      return t("warn.httpsCertificate", warning.hostname, warning.issuer)
    case "httpOnly":
      return httpOnlySentence(t, warning)
    case "configNotRolledBack":
      return t("warn.configNotRolledBack", warning.workload.name)
    case "storageClassUnknown":
      return t("warn.storageClassUnknown", warning.claim)
    case "readWriteOnceShared":
      return t("warn.readWriteOnceShared", warning.workload.name)
    case "readWriteOncePodShared":
      return t("warn.readWriteOncePodShared", warning.workload.name)
    case "podReplaced":
      return t(
        "warn.podReplaced",
        warning.pod,
        `${kindName(t, warning.owner.kind)} ${warning.owner.name}`,
      )
    case "stillUsed":
      return warning.target.kind === "PersistentVolumeClaim"
        ? t(
            "warn.claimStillMounted",
            warning.target.name,
            names(t, warning.workloads),
            warning.workloads.length,
          )
        : t(
            "warn.stillUsed",
            warning.target.name,
            names(t, warning.workloads),
            warning.workloads.length,
          )
    case "networkPolicyRemoved":
      return networkPolicyRemovedSentence(t, warning)
    case "debugContainerStays":
    case "debugContainerReused":
    case "toolsPod":
    case "toolsPodReused":
      return ""
    default:
      return accessWarning(t, warning)
  }
}

function networkPolicyRemovedSentence(
  t: Translate,
  warning: Extract<Schemas.PlanWarning, { type: "networkPolicyRemoved" }>,
): string {
  return t("common.sentences", [
    warning.ingressOpened.length > 0
      ? t("warn.ingressOpened", names(t, warning.ingressOpened), warning.ingressOpened.length)
      : undefined,
    warning.egressOpened.length > 0
      ? t("warn.egressOpened", names(t, warning.egressOpened))
      : undefined,
    warning.connectionsOpened.length > 0
      ? t(
          "warn.connectionsOpened",
          bounded(
            t,
            warning.connectionsOpened.map((c) => `${c.from.name} → ${c.to.name}`),
          ).text,
        )
      : undefined,
  ])
}

function httpOnlySentence(
  t: Translate,
  warning: Extract<Schemas.PlanWarning, { type: "httpOnly" }>,
): string {
  switch (warning.reason) {
    case "certificatesElsewhere":
      return t("warn.httpOnlyElsewhere", warning.hostname, warning.route ?? "")
    case "wildcardNeedsDns01":
      return t("warn.httpOnlyWildcard", warning.hostname)
    default:
      return t("warn.httpOnlyNoIssuer", warning.hostname)
  }
}

function routeWarning(
  t: Translate,
  warning: Extract<
    Schemas.PlanWarning,
    {
      type:
        | "ownCertificate"
        | "issuerShared"
        | "routeDeleted"
        | "domainMoved"
        | "permanentRedirect"
        | "passwordOverHttp"
    }
  >,
): string {
  switch (warning.type) {
    case "ownCertificate":
      return t("warn.ownCertificate", warning.hostname, warning.notAfter.slice(0, 10))
    case "issuerShared":
      return t(
        "warn.issuerShared",
        warning.route,
        warning.issuer,
        t("common.list", warning.hostnames),
      )
    case "domainMoved":
      return t(
        "warn.domainMoved",
        warning.hostname,
        `${kindName(t, warning.from.kind)} ${warning.from.name}`,
        `${kindName(t, warning.to.kind)} ${warning.to.name}`,
      )
    case "permanentRedirect":
      return t("warn.permanentRedirect", warning.hostname)
    case "passwordOverHttp":
      return t("warn.passwordOverHttp", t("common.list", warning.hostnames))
    case "routeDeleted":
      return t(
        "warn.routeDeleted",
        `${kindName(t, warning.route.kind)} ${warning.route.name}`,
        warning.hostname,
      )
  }
}

function accessWarning(
  t: Translate,
  warning: Extract<
    Schemas.PlanWarning,
    {
      type:
        | "taskImageCopied"
        | "commandUnproven"
        | "permanentRedirect"
        | "passwordOverHttp"
        | "publicPort"
        | "publicPortBlocked"
        | "removesCapabilities"
        | "ownCertificate"
        | "issuerShared"
        | "routeDeleted"
        | "domainMoved"
        | "madeUnlisted"
    }
  >,
): string {
  switch (warning.type) {
    case "madeUnlisted":
      return t("warn.madeUnlisted")
    case "commandUnproven":
      return t(`warn.commandUnproven.${warning.reason}`, warning.workload.name)
    case "taskImageCopied":
      return t("warn.taskImageCopied", warning.from.name, warning.image)
    case "publicPort":
      return warning.dataStore
        ? t("warn.publicDatabase", warning.workload.name)
        : t("warn.publicPort", portName(warning.port, warning.protocol))
    case "removesCapabilities":
      return t(
        "warn.removesCapabilities",
        t(
          "common.list",
          warning.containers.map((c) => `${c.container} (${c.capabilities.join(", ")})`),
        ),
      )
    case "publicPortBlocked":
      return t(
        "warn.publicPortBlocked",
        portName(warning.port, warning.protocol),
        t("common.list", warning.policies),
      )
    default:
      return routeWarning(t, warning)
  }
}
