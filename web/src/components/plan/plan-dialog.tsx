import { useQuery } from "@tanstack/react-query"
import { useNavigate } from "@tanstack/react-router"
import { Fragment, useRef, useState, type ReactNode, type RefObject } from "react"
import { createPortal } from "react-dom"
import ArrowsClockwiseIcon from "~icons/ph/arrows-clockwise"
import CaretLeftIcon from "~icons/ph/caret-left"
import CaretRightIcon from "~icons/ph/caret-right"

import { toProblem, type Problem as ProblemBody, type Schemas } from "@/api/client"
import { namespaceQuery, projectQuery } from "@/api/queries/projects"
import { LoadingRows } from "@/components/page"
import {
  actionOf,
  claimDataSaid,
  describe,
  type CommandChange,
  type Description,
  type StartOf,
} from "@/components/plan/describe"
import { bounded, type MountsOf } from "@/components/plan/groups"
import { ChangedFields } from "@/components/plan/changed-fields"
import { PlanGroups } from "@/components/plan/groups-view"
import { KubeWarnings, warnedObject } from "@/components/plan/kube-warnings"
import { useApplyReviewed } from "@/components/plan/apply-reviewed"
import type { PlanAsk } from "@/components/plan/planner"
import type { Open } from "@/components/plan/shell"
import { DeletionRows } from "@/components/plan/deletion-rows"
import { plannedObjects } from "@/components/plan/planned-objects"
import { DataLosses, PlanPreview } from "@/components/plan/preview"
import { OwnedChoice, useOwnedPlan } from "@/components/plan/owned-choice"
import { deletesService, type Offered } from "@/model/owned-choice"
import { ProjectDeletion } from "@/components/plan/project-deletion"
import { YamlButton } from "@/components/plan/yaml-button"
import { changedSince, type Reviewed } from "@/components/plan/replan"
import { Problem } from "@/components/problem"
import { StatusDot } from "@/components/status"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Label } from "@zeabur-oss/design-system/components/label"
import { DiffBlock } from "@/components/yaml"
import { useT, writeSentence, type Translate } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { cn } from "@/lib/utils"
import { toolNotes, type Skipped, type ToolNote } from "@/model/managed"
import { startDiff } from "@/model/start-command"
import { generatedSecrets } from "@/model/app-templates"
import { asksMore, cutsOff } from "@/model/decision"
import { aroundName } from "@/model/typed-name"
import { portName } from "@/model/public-ports"
import { projectDeletionOf } from "@/model/project-deletion"
import { scratchRows } from "@/model/replace-effects"
import type { PodsOf } from "@/model/undo"
import type { Health } from "@/model/service"
import { SummaryRows } from "@/components/plan/summary-rows"

/** The description, and the line of it that is under the title. */
type Told = Description & { lead?: string }

/** A sentence, and the full names behind its "and N more". */
interface Said {
  text: string
  hint?: string
  names?: string[]
  /** A plan line's dot; warn when left out. */
  health?: Health
}

interface PlanProps {
  open: Open
  onClose: () => void
  reopen: (ask: PlanAsk, reviewed?: Reviewed) => void
  onRefused?: (problem: ProblemBody) => void
}

/** Puts the worst that happens, else the first line, under the title. */
function sayWorst(
  t: Translate,
  description: Description,
): { sentence?: string; description: Told } {
  const { risk, consequence, lines, more } = description
  const [first] = lines
  // A sentence that leaves names out is in the body, where Show all lists them.
  if (more[risk ?? first ?? ""]) return { description }
  return {
    sentence: risk ?? t("common.sentences", [first, consequence]),
    description: {
      ...description,
      risk: undefined,
      consequence: undefined,
      lead: risk ? undefined : first,
    },
  }
}

/** What the dialog says: `sentence` under the title, then the description. A form that says it in
 * rows, and a project's deletion, have their own sentence in place of the plan's list. */
function sayPlan(
  t: Translate,
  ask: PlanAsk,
  plan: Schemas.PlanResponse,
  { podsOf, mountsOf, startOf }: ReturnType<typeof useServicesNow>,
) {
  const description = describe(t, ask, plan, podsOf, mountsOf, startOf)
  const deletion = projectDeletionOf(plan.warnings)
  const intro = ask.summary?.rows
    ? (ask.summary.intro?.(plan) ?? ask.summary.lines.join(t("common.gap")))
    : deletion && t("deletion.intro")
  if (intro !== undefined) return { sentence: intro, brief: true, deletion, description }
  return { brief: false, ...sayWorst(t, description) }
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
  const t = useT()
  const asked = ask.summary?.rows ?? []
  const rows = typeof asked === "function" ? (plan.preview ? asked(plan.preview) : []) : asked
  return <SummaryRows rows={[...rows, ...scratchRows(t, plan.preview?.dataLoss ?? [])]} />
}

function PlanSays({
  project,
  ask,
  plan,
  said,
  offered,
}: {
  project: string
  ask: PlanAsk
  plan: Schemas.PlanResponse
  said: ReturnType<typeof sayPlan>
  offered?: Offered[]
}) {
  if (!said.brief)
    return (
      <PlanBody
        project={project}
        plan={plan}
        skipped={ask.skipped}
        notes={ask.notes}
        description={said.description}
        first={ask.first}
        offered={offered}
      />
    )
  return (
    <div className="flex flex-col gap-4 empty:hidden">
      <DataLosses preview={plan.preview} warnedClaims={warnedClaims(plan)} scratch={false} />
      <AskedRows ask={ask} plan={plan} />
      <Warnings project={project} plan={plan} skipped={ask.skipped} />
    </div>
  )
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

/** Edited YAML shows its changed lines first; any other plan has them behind the YAML button. */
const editsYaml = ({ decision }: Schemas.PlanResponse) =>
  decision.reasons.some(({ reason }) => reason === "yamlEdit")

/** What the plan of an ask says, once it is read. */
function useReading(open: Open) {
  const t = useT()
  const asked = useOwnedPlan(open)
  const { ask, plan } = asked
  const now = useServicesNow(open.project)
  const data = plan.isFetching ? undefined : plan.data
  if (!data) return { asked, action: actionOf(t, ask) }
  const said = sayPlan(t, ask, data, now)
  const edits = editsYaml(data)
  return {
    asked,
    data,
    said,
    action: said.description.action ?? actionOf(t, ask),
    wide: !!said.description.facts || edits,
    objects: edits ? undefined : plannedObjects(data.objects),
  }
}

/** The plan of an ask: what it says, and its buttons. */
function usePlan(props: PlanProps) {
  const { open, onClose, onRefused, reopen } = props
  const { asked, data, said, action, wide, objects } = useReading(open)
  const { ask, plan } = asked
  const apply = useApplyReviewed(open.project, reopen)
  const [yaml, showYaml] = useState(!!ask.yaml)
  const [typed, setTyped] = useState("")
  const name = useRef<HTMLInputElement>(null)
  const typeName = plan.data?.decision.typeName

  const cancel = () => {
    if (plan.isError) onRefused?.(toProblem(plan.error))
    onClose()
  }
  const confirm = () => {
    if (!data) return
    // The YAML came first, so what the server asks is not seen yet.
    if (yaml && ask.yaml && asksMore(data.decision, ask.says)) return showYaml(false)
    void apply(ask, data, open)
    onClose()
  }
  return {
    wide,
    title: ask.title,
    sentence: said?.sentence,
    cancel,
    content: (yaml && objects) || (
      <>
        <Review asked={asked} props={props} cancel={cancel} said={said} />
        {typeName ? (
          <TypeName name={typeName} typed={typed} onType={setTyped} input={name} />
        ) : null}
      </>
    ),
    left: (
      <YamlOrBack
        yaml={yaml}
        offered={!!objects}
        // A form's YAML button opened this, so its way back is the form.
        onBack={ask.yaml ? cancel : () => showYaml(false)}
        onYaml={() => showYaml(true)}
      />
    ),
    action: plan.isError ? null : (
      <ConfirmButton decision={data?.decision} label={action} typed={typed} onConfirm={confirm} />
    ),
    name,
  }
}

/** Names the change; waits for the plan and for the name it wants typed. */
function ConfirmButton({
  decision,
  label,
  typed,
  onConfirm,
}: {
  decision: Schemas.Decision | undefined
  label: string
  typed: string
  onConfirm: () => void
}) {
  const ready = decision && (!decision.typeName || typed.trim() === decision.typeName)
  return (
    <Button
      size="sm"
      variant={decision && cutsOff(decision) ? "destructive" : "default"}
      disabled={!ready}
      onClick={onConfirm}
    >
      {label}
    </Button>
  )
}

/** What the plan does, with what the person can still choose. */
function Review({
  asked,
  props,
  cancel,
  said,
}: {
  asked: ReturnType<typeof useOwnedPlan>
  props: PlanProps
  cancel: () => void
  said: ReturnType<typeof sayPlan> | undefined
}) {
  const { plan } = asked
  const { reviewed } = props.open
  return (
    <>
      {reviewed && plan.data && !plan.isFetching ? (
        <Replanned reviewed={reviewed} plan={plan.data} />
      ) : null}
      <ReviewBody asked={asked} props={props} cancel={cancel} said={said} />
      <PlanOptions asked={asked} props={props} deletion={said?.deletion} />
    </>
  )
}

/** The way to the changed YAML, and back. */
function YamlOrBack({
  yaml,
  offered,
  onBack,
  onYaml,
}: {
  yaml: boolean
  /** Whether the plan has YAML to show. */
  offered: boolean
  onBack: () => void
  onYaml: () => void
}) {
  const t = useT()
  if (!yaml) return offered ? <YamlButton onClick={onYaml} /> : null
  return (
    <Button variant="ghost" size="sm" className="mr-auto" onClick={onBack}>
      <CaretLeftIcon aria-hidden="true" data-icon="inline-start" />
      {t("plan.back")}
    </Button>
  )
}

function PlanOptions({
  asked,
  props,
  deletion,
}: {
  asked: ReturnType<typeof useOwnedPlan>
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
        data={plan.data?.decision.deletion?.data}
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
  said,
}: {
  asked: ReturnType<typeof useOwnedPlan>
  props: PlanProps
  cancel: () => void
  said: ReturnType<typeof sayPlan> | undefined
}) {
  const t = useT()
  const { ask, plan } = asked
  const { project, hooks } = props.open
  if (plan.isPending || plan.isFetching)
    return <LoadingRows label={t("plan.planning")} rows={ask.yaml ? 3 : 1} />
  if (plan.isError) {
    const at = toProblem(plan.error).at
    return (
      <RefusedPlan where={at ? hooks?.where?.(at) : undefined} onShow={cancel}>
        <Problem error={plan.error} />
      </RefusedPlan>
    )
  }
  if (!said) return null
  return (
    <PlanSays project={project} ask={ask} plan={plan.data} said={said} offered={asked.offered} />
  )
}

/** The name to type before a change that cannot be undone. */
function TypeName({
  name,
  typed,
  onType,
  input,
}: {
  name: string
  typed: string
  onType: (typed: string) => void
  input: RefObject<HTMLInputElement | null>
}) {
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

export function PlanDialog(props: PlanProps) {
  const t = useT()
  const { wide, title, sentence, cancel, content, left, action, name } = usePlan(props)
  const close = useRef<HTMLButtonElement>(null)
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : cancel())}>
      <DialogContent
        variant={wide ? "wide" : "compact"}
        initialFocus={() => name.current ?? close.current}
      >
        <DialogHeader closeLabel={t("common.close")}>
          <DialogTitle className="break-words">{title}</DialogTitle>
          {sentence ? <DialogDescription>{sentence}</DialogDescription> : null}
        </DialogHeader>
        <DialogBody>{content}</DialogBody>
        <DialogFooter>
          {left}
          <Button ref={close} variant="ghost" size="sm" onClick={cancel}>
            {t("plan.cancel")}
          </Button>
          {action}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** The plan as the second step of a drawer: its body here, its buttons in the drawer's footer. */
export function PlanStep({ footer, ...props }: PlanProps & { footer: HTMLElement | null }) {
  const t = useT()
  const { sentence, cancel, content, left, action } = usePlan(props)
  const toForm = !props.open.ask.yaml
  return (
    <div className="flex flex-col gap-4">
      {sentence ? <p className="text-sm">{sentence}</p> : null}
      {content}
      {footer
        ? createPortal(
            <div className="flex w-full flex-wrap items-center justify-end gap-2">
              {left}
              {toForm ? (
                <Button variant="ghost" size="sm" onClick={cancel}>
                  {t("plan.back")}
                </Button>
              ) : null}
              {action}
            </div>,
            footer,
          )
        : null}
    </div>
  )
}

/** The plan made again after an apply was refused because the project moved on: what it writes
 * now that it did not, and what it no longer writes. */
function Replanned({ reviewed, plan }: { reviewed: Reviewed; plan: Reviewed }) {
  const t = useT()
  const { added, dropped, replaced } = changedSince(t, reviewed, plan)
  return (
    <Alert variant="info" role="status">
      <ArrowsClockwiseIcon aria-hidden="true" />
      <AlertDescription>
        <p>{t("plan.replanned")}</p>
        {replaced.length > 0 ? (
          <Line said={namedText(t, replaced, (list) => t("effects.now.replaced", list))} />
        ) : null}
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
  if (!said.names)
    return (
      <p className={className}>
        {said.text}
        {said.hint ? <span className="block type-meta text-secondary">{said.hint}</span> : null}
      </p>
    )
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

const inRows = new Set<Schemas.PlanWarning["type"]>([
  "deletesOwned",
  "deletesDependents",
  "stillUsed",
  "stays",
])

/** What a deletion takes, who it affects and what stays, in a fixed order; no row for what the
 * title says already. */
function deletionRows(
  t: Translate,
  { objects, warnings, decision }: Schemas.PlanResponse,
  listed: (object: Schemas.ObjectName) => boolean,
) {
  const deleted = objects
    .filter((o) => o.write.type === "delete" && !listed(o.target))
    .map(({ target }) => target)
  if (deleted.length === 0) return []
  const dependents = warnings.flatMap((w) => (w.type === "deletesDependents" ? w.dependents : []))
  const gone = [...deleted, ...dependents].map((o) => `${kindName(t, o.kind)} ${o.name}`)
  const affected = decision.deletion?.affected?.map((w) => w.name) ?? []
  const of = (types: Schemas.PlanWarning["type"][]) =>
    warningsSaid(
      t,
      warnings.filter((w) => types.includes(w.type)),
    ).map(({ text, names }) => ({ text, names }))
  const rows: { row: "gone" | "affected" | "kept"; said: Said[] }[] = [
    { row: "gone", said: gone.length > 1 ? [namedText(t, gone, (list) => list)] : [] },
    {
      row: "affected",
      said: [
        ...(decision.deletion && !decision.deletion.affected
          ? [{ text: t("deletionRow.affectedUnread") }]
          : []),
        ...(affected.length > 0
          ? [namedText(t, affected, (list) => t("deletionRow.cantReach", list))]
          : []),
        ...of(["stillUsed"]),
      ],
    },
    { row: "kept", said: of(["stays"]) },
  ]
  return rows.filter(({ said }) => said.length > 0)
}

/** Where the values the apply generates go, when the plan generates any. */
function generatedNote(t: Translate, plan: Schemas.PlanResponse) {
  const secrets = generatedSecrets(plan.objects)
  return secrets.length > 0 ? [t("plan.generated", t("common.list", secrets))] : []
}

/** What to know before applying: Zeabur's warnings, then Kubernetes's. */
function Warnings({
  project,
  plan,
  skipped,
  rowed = false,
}: {
  project: string
  plan: Schemas.PlanResponse
  skipped?: Skipped[]
  /** The rows of a deletion say what goes, what is affected and what stays. */
  rowed?: boolean
}) {
  const t = useT()
  const warnings: Said[] = [
    ...warningsSaid(
      t,
      plan.warnings.filter((w) => !(rowed && inRows.has(w.type))),
    ),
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

/** What the plan does, a line for each change, less the one under the title. */
function Sentences({
  description: { lines, more, commands, risk, consequence, lead },
}: {
  description: Told
}) {
  return (
    <>
      {[...new Set([risk, ...lines, consequence])].map((line) =>
        line === undefined ? null : (
          <Fragment key={line}>
            {line === lead ? null : (
              <Line said={{ text: line, names: more[line] }} className="text-sm" />
            )}
            <CommandDiff change={commands[line]} />
          </Fragment>
        ),
      )}
    </>
  )
}

function Facts({ facts }: { facts: NonNullable<Description["facts"]> }) {
  const t = useT()
  return (
    <p className="text-sm">
      {facts.map((fact, i) => (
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
  )
}

function PlanBody({
  project,
  plan,
  skipped,
  notes = [],
  description,
  first,
  offered = [],
}: {
  project: string
  plan: Schemas.PlanResponse
  skipped?: Skipped[]
  notes?: string[]
  description: Told
  first: PlanAsk["first"]
  /** What the person chooses below, which the rows leave out. */
  offered?: Offered[]
}) {
  const t = useT()
  const { facts, cost, edits, outcomes } = description
  const listed = (object: Schemas.ObjectName) =>
    offered.some((o) => o.object.kind === object.kind && o.object.name === object.name)
  const rows = deletionRows(t, plan, listed)
  return (
    <div className="flex flex-col gap-3 empty:hidden">
      {facts ? <Facts facts={facts} /> : null}
      <Sentences description={description} />
      {editsYaml(plan) ? plannedObjects(plan.objects) : null}
      {[...notes, ...generatedNote(t, plan), ...(cost ? [cost] : [])].map((note) => (
        <p key={note} className="text-sm text-secondary">
          {note}
        </p>
      ))}
      <DeletionRows
        rows={rows.map(({ row, said }) => ({
          row,
          said: said.map((one) => <Line key={one.text} said={one} />),
        }))}
        data={plan.decision.deletion?.data?.filter(({ object }) => !listed(object))}
        first={first}
      />
      <PlanPreview
        plan={plan}
        warnedClaims={warnedClaims(plan)}
        said={description.said}
        rollouts={!outcomes && rows.length === 0}
        removals={description.listsRemovals}
        saidIn={description.lines}
      />
      <Warnings project={project} plan={plan} skipped={skipped} rowed={rows.length > 0} />
      {facts ? <PlanGroups edits={edits} outcomes={outcomes} /> : null}
    </div>
  )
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
export function warningsSaid(t: Translate, warnings: Schemas.PlanWarning[]): Said[] {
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
    if (w.type === "buildsUnknown")
      return [{ text: t("warn.buildsUnknown"), hint: t("warn.buildsUnknownHint"), health: "idle" }]
    return [warningText(t, w)]
  })
}

type WorkloadsWarning = Extract<
  Schemas.PlanWarning,
  { type: "restartNeeded" | "reloaderRestarts" | "stillUsed" }
>

const objectName = (t: Translate, { kind, name }: { kind: string; name: string }) =>
  `${kindName(t, kind)} ${name}`

const stillUsedSentence: Partial<Record<string, "warn.claimStillMounted" | "warn.storeUsed">> = {
  PersistentVolumeClaim: "warn.claimStillMounted",
  Seaweed: "warn.storeUsed",
  S3Credentials: "warn.storeUsed",
}

const workloadCodes = new Set<string>(["restartNeeded", "reloaderRestarts", "stillUsed"])

function workloadsText(t: Translate, warning: WorkloadsWarning): Said {
  const all = warning.workloads.map((w) => w.name)
  const cut = bounded(t, all).rest.length > 0
  return { text: warningSentence(t, warning.type, warning), names: cut ? all : undefined }
}

type PlainWarning = Extract<
  Schemas.PlanWarning,
  {
    type:
      | "nodeCapacityUnknown"
      | "networkPolicyUnknown"
      | "gatewaysUnknown"
      | "builderRoleUnknown"
      | "buildsPermissionDenied"
  }
>

/** One sentence without a name in it. */
const isPlain = (warning: Schemas.PlanWarning): warning is PlainWarning =>
  warning.type === "nodeCapacityUnknown" ||
  warning.type === "networkPolicyUnknown" ||
  warning.type === "builderRoleUnknown" ||
  warning.type === "buildsPermissionDenied" ||
  warning.type === "gatewaysUnknown"

function claimsText(
  t: Translate,
  warning: Extract<Schemas.PlanWarning, { type: "claimDataMayBeLost" | "claimsUnlisted" }>,
): Said {
  if (warning.type === "claimsUnlisted")
    return namedText(t, warning.claims, (list) =>
      t("warn.claimsUnlisted", warning.target.name, list),
    )
  const said = claimDataSaid(t, warning)
  return { text: said.text, health: said.kept ? "warn" : "fail" }
}

function warningText(
  t: Translate,
  warning: Exclude<
    Schemas.PlanWarning,
    { type: "recreated" | "deletesProject" | "removesFinalizers" | "buildsUnknown" }
  >,
): Said {
  if (workloadCodes.has(warning.type)) return workloadsText(t, warning as WorkloadsWarning)
  if (isPlain(warning)) return { text: t(`warn.${warning.type}`), health: "warn" }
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
    case "claimDataMayBeLost":
    case "claimsUnlisted":
      return claimsText(t, warning)
    case "rightsMissing":
      return namedText(
        t,
        warning.rights.map((r) => `${r.verb} ${r.group ? `${r.resource}.${r.group}` : r.resource}`),
        (list) => t("warn.rightsMissing", list),
      )
    default:
      return { text: warningSentence(t, warning.type, warning), health: healthOf(warning) }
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
    repositoryOnly: () => [object, t("builds.alsoPushes")].join(t("common.sep")),
    notSelected: () => t("warn.staysNotSelected", object),
    usedByDatabase: () => t("warn.staysDatabase", object, warning.database ?? ""),
    usedByRoute: () => t("warn.staysRouteUses", object, owner),
  }
  return sentences[warning.reason]()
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

const usersUnreadSentence = (
  t: Translate,
  { target, resources, projects = [] }: Extract<Schemas.PlanWarning, { type: "usersUnread" }>,
) =>
  [
    ...(resources.length > 0
      ? [t("warn.usersUnread", target.name, t("common.list", resources))]
      : []),
    ...(projects.length > 0 ? [t("warn.keyElsewhere", t("common.list", projects))] : []),
  ].join(t("common.gap"))

type WarningType = Schemas.PlanWarning["type"]
type WarningOf = { [W in Schemas.PlanWarning as W["type"]]: W }
type InOneSentence = Exclude<
  WarningType,
  | "deletesDependents"
  | "deletesOwned"
  | "stays"
  | "buildsUnknown"
  | "rightsMissing"
  | "claimDataMayBeLost"
  | "claimsUnlisted"
  | "recreated"
  | "deletesProject"
  | "removesFinalizers"
  | PlainWarning["type"]
>

/** The debug container and the tools pod have a part of the dialog of their own. */
const saidElsewhere = () => ""

const warningSentences: {
  [K in InOneSentence]: (t: Translate, warning: WarningOf[K]) => string
} = {
  restartNeeded: (t, w) => t("warn.restartNeeded", names(t, w.workloads)),
  reloaderRestarts: (t, w) =>
    t(w.confirmed ? "warn.reloaderRestarts" : "warn.reloaderMayRestart", names(t, w.workloads)),
  someNodes: (t, w) => t("warn.someNodes", w.template, w.others.join(", "), w.selected),
  tlsHostChanged: (t, w) => t("warn.tlsHostChanged", w.hostname, w.route),
  httpsCertificate: (t, w) => t("warn.httpsCertificate", w.hostname, w.issuer),
  httpOnly: httpOnlySentence,
  configNotRolledBack: (t, w) => t("warn.configNotRolledBack", w.workload.name),
  storageClassUnknown: (t, w) => t("warn.storageClassUnknown", w.claim),
  readWriteOnceShared: (t, w) => t("warn.readWriteOnceShared", w.workload.name),
  readWriteOncePodShared: (t, w) => t("warn.readWriteOncePodShared", w.workload.name),
  podReplaced: (t, w) => t("warn.podReplaced", w.pod, objectName(t, w.owner)),
  stillUsed: (t, w) =>
    t(
      stillUsedSentence[w.target.kind] ?? "warn.stillUsed",
      w.target.name,
      names(t, w.workloads),
      w.workloads.length,
    ),
  networkPolicyRemoved: networkPolicyRemovedSentence,
  debugContainerStays: saidElsewhere,
  debugContainerReused: saidElsewhere,
  toolsPod: saidElsewhere,
  toolsPodReused: saidElsewhere,
  madeUnlisted: (t, w) => t("warn.madeUnlisted", w.resources.join(","), w.label),
  usersUnread: usersUnreadSentence,
  commandUnproven: (t, w) => t(`warn.commandUnproven.${w.reason}`, w.workload.name),
  taskImageCopied: (t, w) => t("warn.taskImageCopied", w.from.name, w.image),
  publicPort: (t, w) =>
    w.dataStore
      ? t("warn.publicDatabase", w.workload.name)
      : t("warn.publicPort", portName(w.port, w.protocol)),
  removesCapabilities: (t, w) =>
    t(
      "warn.removesCapabilities",
      t(
        "common.list",
        w.containers.map((c) => `${c.container} (${c.capabilities.join(", ")})`),
      ),
    ),
  publicPortBlocked: (t, w) =>
    t("warn.publicPortBlocked", portName(w.port, w.protocol), t("common.list", w.policies)),
  ownCertificate: (t, w) => t("warn.ownCertificate", w.hostname, w.notAfter.slice(0, 10)),
  issuerShared: (t, w) => t("warn.issuerShared", w.route, w.issuer, t("common.list", w.hostnames)),
  domainMoved: (t, w) =>
    t("warn.domainMoved", w.hostname, objectName(t, w.from), objectName(t, w.to)),
  permanentRedirect: (t, w) => t("warn.permanentRedirect", w.hostname),
  passwordOverHttp: (t, w) => t("warn.passwordOverHttp", t("common.list", w.hostnames)),
  routeDeleted: (t, w) => t("warn.routeDeleted", objectName(t, w.route), w.hostname),
}

const warningSentence = <K extends InOneSentence>(
  t: Translate,
  type: K,
  warning: WarningOf[K],
): string => warningSentences[type](t, warning)
