// Installing or removing a catalog component: the plan's steps, then each step applied in turn
// while the page waits for the one before it to be ready.
import { useQuery } from "@tanstack/react-query"
import { useEffect, useState } from "react"

import type { Schemas } from "@/api/client"
import { planComponent } from "@/api/zeabur"
import { reviewOnce } from "@/api/queries"
import { DocsLink } from "@/components/docs-link"
import {
  fieldsOf,
  InputsForm,
  InputsReview,
  isEmpty,
  isMissing,
  isOffered,
  type Fields,
  type Values,
} from "@/components/component-inputs"
import { Frame } from "@/components/members/frame"
import { LoadingRows } from "@/components/page"
import { KubeWarnings } from "@/components/plan/kube-warnings"
import { Problem } from "@/components/problem"
import { StatusPill } from "@/components/status"
import { YamlBlock } from "@/components/yaml"
import { useI18n, useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { type Install, dismissInstall, installOf, installs, startInstall } from "@/lib/installs"
import { formatTime } from "@/lib/format"
import { useNow } from "@/lib/page-visible"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"

const health = {
  pending: "idle",
  waiting: "progress",
  ready: "ok",
  failed: "fail",
} as const

const planQuery = (
  id: string,
  action: Schemas.ComponentAction,
  values: Values = {},
  takeOver: Schemas.TakeOver[] = [],
) => ({
  queryKey: ["component-plan", id, action, values, takeOver],
  queryFn: ({ signal }: { signal: AbortSignal }) =>
    planComponent(id, { action, values, takeOver }, { signal }),
  ...reviewOnce,
})

/** Installs the component until its install plan is done, then removes it. The server's plan
 * decides, because only the server sees every object Zeabur wrote. The action stays while the
 * dialog is open, so a failed install is tried again and not removed. After Zeabur wrote a step,
 * the install dialog also offers removal, for an install that cannot finish. An installed
 * component is offered removal when its install plan is refused, for example when a dependency
 * was removed. It is offered new values when its component asks for any. An install that this
 * tab runs goes on when the dialog closes. The dialog shows it again when it opens. */
export function ComponentPlan({
  id,
  name,
  installed,
  onClose,
}: {
  id: string
  name: string
  installed: boolean
  onClose: () => void
}) {
  const install = useQuery(planQuery(id, "install"))
  const [action, setAction] = useState<Schemas.ComponentAction | undefined>(
    () => installOf(installs.get(), id)?.action,
  )
  // Closing forgets an install that ended; one that runs goes on.
  const close = () => {
    dismissInstall(id)
    onClose()
  }
  const [editing, setEditing] = useState(false)
  if (action === undefined && install.data) setAction(install.data.done ? "remove" : "install")
  const changeValues = () => {
    setEditing(true)
    setAction("install")
  }
  if (action)
    return (
      <PlanDialog
        key={action}
        id={id}
        name={name}
        action={action}
        editing={editing}
        onClose={close}
        onRemove={action === "install" ? () => setAction("remove") : undefined}
        onEdit={
          action === "remove" && install.data && !isEmpty(fieldsOf(install.data))
            ? changeValues
            : undefined
        }
      />
    )
  return (
    <PlanLoading
      name={name}
      installed={installed}
      error={install.isError ? install.error : undefined}
      onClose={close}
      onRemove={() => setAction("remove")}
    />
  )
}

/** Why the dialog cannot open: the cluster's components could not be read. */
export function PlanUnreadable({
  id,
  error,
  onClose,
}: {
  id: string
  error: Error
  onClose: () => void
}) {
  const t = useT()
  return (
    <Frame
      title={t("installer.installTitle", id)}
      wide
      onClose={onClose}
      footer={
        <Button size="sm" onClick={onClose}>
          {t("common.close")}
        </Button>
      }
    >
      <Problem error={error} />
    </Frame>
  )
}

/** The install plan while it loads, or why it was refused. */
function PlanLoading({
  name,
  installed,
  error,
  onClose,
  onRemove,
}: {
  name: string
  installed: boolean
  error: Error | undefined
  onClose: () => void
  onRemove: () => void
}) {
  const t = useT()
  return (
    <Frame
      title={t("installer.installTitle", name)}
      wide
      onClose={onClose}
      footer={
        <>
          <Button variant="ghost" size="sm" onClick={onClose}>
            {t("plan.cancel")}
          </Button>
          {installed && error ? (
            <Button variant="outline" size="sm" onClick={onRemove}>
              {t("settings.removeCommand")}
            </Button>
          ) : null}
        </>
      }
    >
      {error ? <Problem error={error} /> : <LoadingRows label={t("plan.planning")} rows={3} />}
    </Frame>
  )
}

/** An install whose component asks for values shows a field for each until none is missing and
 * the person checks the changes; every apply then sends the values the plan was made with. */
function PlanDialog({
  id,
  name,
  action,
  editing,
  onClose,
  onRemove,
  onEdit,
}: {
  id: string
  name: string
  action: Schemas.ComponentAction
  editing: boolean
  onClose: () => void
  onRemove?: () => void
  onEdit?: () => void
}) {
  const t = useT()
  const [{ values, takeOver }, setRequest] = useState<{
    values: Values
    takeOver: Schemas.TakeOver[]
  }>(() => {
    const install = installOf(installs.get(), id)
    return install?.action === action ? install : { values: {}, takeOver: [] }
  })
  const setValues = (next: Values) => setRequest({ values: next, takeOver })
  const plan = useQuery(planQuery(id, action, values, takeOver))
  const { shown, running, start, error } = useApplying(
    id,
    name,
    action,
    values,
    takeOver,
    plan.data,
  )
  const takeOverOf = running
    ? undefined
    : (write: Schemas.ObjectWrite) =>
        setRequest({ values, takeOver: [...takeOver, takenOver(write)] })
  const form = useInputs(shown, running, editing, setValues)
  return (
    <Frame
      title={t(titles[action], name)}
      wide={!singleChartFailure(shown)}
      onClose={onClose}
      footer={
        <Footer
          action={action}
          running={running}
          onClose={onClose}
          onStart={start}
          {...footerOf({
            shown,
            running,
            form,
            onEdit: action === "remove" ? onEdit : form.edit,
            onRemove,
          })}
        />
      }
    >
      {form.asking ? (
        <InputsForm
          fields={form.fields}
          values={form.draft}
          checked={form.checked}
          onChange={form.setDraft}
        >
          <GitOpsLink plan={shown} />
        </InputsForm>
      ) : null}
      <PlanContent
        name={name}
        pending={plan.isPending}
        error={plan.isError ? plan.error : undefined}
        plan={form.asking ? undefined : shown}
        onTakeOver={takeOverOf}
      />
      {error ? <Problem error={error} /> : null}
      {form.asking ? null : <GitOpsLink plan={shown} />}
    </Frame>
  )
}

function singleChartFailure(plan?: Schemas.ComponentPlan) {
  return plan?.steps.length === 1 && !!plan.steps[0]?.chart?.job?.failure
}

function GitOpsLink({ plan }: { plan?: Schemas.ComponentPlan }) {
  const t = useT()
  if (
    plan?.action !== "install" ||
    plan.done ||
    plan.steps.some((step) => step.state !== "pending")
  )
    return null
  return (
    <DocsLink page="cluster/components" anchor={t("components.gitopsAnchor")}>
      {t("components.gitops")}
    </DocsLink>
  )
}

const titles = { install: "installer.installTitle", remove: "installer.removeTitle" } as const

/** The footer's plan and buttons: none of them change an install that runs or is done, and the
 * plan waits while the form asks for values. */
function footerOf({
  shown,
  running,
  form,
  onEdit,
  onRemove,
}: {
  shown: Schemas.ComponentPlan | undefined
  running: boolean
  form: { asking: boolean; first: boolean; check: () => void }
  onEdit?: () => void
  onRemove?: () => void
}) {
  const idle = !running && !shown?.done
  const written = shown?.steps.some((s) => s.state !== "pending") ?? false
  return {
    plan: form.asking ? undefined : shown,
    onCheck: form.asking ? form.check : undefined,
    first: form.first,
    onEdit: idle ? onEdit : undefined,
    onRemove: !running && written ? onRemove : undefined,
  }
}

/** An install that has not written anything yet, of a component with something to set. */
const startsWithForm = (plan: Schemas.ComponentPlan | undefined, fields: Fields) =>
  plan?.action === "install" && plan.steps.every((s) => s.state === "pending") && isOffered(fields)

const needsValues = (plan: Schemas.ComponentPlan | undefined, fields: Fields) =>
  isMissing(fields) && !plan?.done

/** The values a component asks for: a first install starts with the form, which also shows while a
 * value is missing or the person changes them. Checking the changes plans with them. */
function useInputs(
  shown: Schemas.ComponentPlan | undefined,
  running: boolean,
  editFirst: boolean,
  onCheck: (values: Values) => void,
) {
  const [draft, setDraft] = useState<Values>({})
  const [checked, setChecked] = useState(false)
  const [editing, setEditing] = useState(editFirst)
  const fields = useLastFields(shown)
  const first = !checked && startsWithForm(shown, fields)
  const wanted = editing || first || needsValues(shown, fields)
  const asking = !running && wanted && !isEmpty(fields)
  const check = () => {
    onCheck(draft)
    setChecked(true)
    setEditing(false)
  }
  const edit = asking || isEmpty(fields) ? undefined : () => setEditing(true)
  return { fields, draft, setDraft, checked, asking, first: first && !editing, check, edit }
}

/** The releases and Secret keys of the last plan, kept while a new plan loads. */
function useLastFields(shown: Schemas.ComponentPlan | undefined) {
  const [fields, setFields] = useState<Fields>({ releases: [], secrets: [] })
  const next = shown && fieldsOf(shown)
  const changed = next && (next.releases !== fields.releases || next.secrets !== fields.secrets)
  if (changed && !(isEmpty(next) && isEmpty(fields))) setFields(next)
  return fields
}

/** A plan this tab applied wins over the dialog's own query, which the server can refuse once a
 * removal is done. */
function PlanContent({
  name,
  pending,
  error,
  plan,
  onTakeOver,
}: {
  name: string
  pending: boolean
  error: Error | undefined
  plan: Schemas.ComponentPlan | undefined
  onTakeOver?: (write: Schemas.ObjectWrite) => void
}) {
  const t = useT()
  if (plan) return <PlanBody name={name} plan={plan} onTakeOver={onTakeOver} />
  if (pending) return <LoadingRows label={t("plan.planning")} rows={3} />
  return error ? <Problem error={error} /> : null
}

/** The install this tab runs for the component, while it has the action, values and take-over the
 * dialog shows: its plan replaces the dialog's own once it applied a step. */
function useApplying(
  id: string,
  name: string,
  action: Schemas.ComponentAction,
  values: Values,
  takeOver: Schemas.TakeOver[],
  planned: Schemas.ComponentPlan | undefined,
) {
  const install = installOf(installs.useValue(), id)
  const mine = install && runs(install, action, values, takeOver) ? install : undefined
  const start = (reviewed: Schemas.ComponentPlan) =>
    startInstall({ id, name, action, values, takeOver }, reviewed)
  return {
    shown: mine?.plan ?? planned,
    running: mine?.running ?? false,
    start,
    error: mine?.error,
  }
}

const runs = (
  install: Install,
  action: Schemas.ComponentAction,
  values: Values,
  takeOver: Schemas.TakeOver[],
) => install.action === action && install.values === values && install.takeOver === takeOver

/** The footer button of each action: before it starts, and while it runs. */
const labels = {
  install: ["settings.installCommand", "components.installing"],
  remove: ["settings.removeCommand", "components.removing"],
} as const

function recoveredOutside(plan?: Schemas.ComponentPlan) {
  return plan?.action === "install" && plan.steps.some((step) => step.chart?.deployedOutside)
}

function footerLabels(
  action: Schemas.ComponentAction,
  running: boolean,
  plan?: Schemas.ComponentPlan,
) {
  const [idle, busy] = labels[action]
  if (running) return ["components.hide", busy] as const
  if (action === "install" && plan?.steps.some((step) => step.state === "failed"))
    return ["common.close", "common.retry"] as const
  return ["plan.cancel", idle] as const
}

function Footer({
  action,
  plan,
  running,
  onClose,
  onStart,
  onCheck,
  first,
  onEdit,
  onRemove,
}: {
  action: Schemas.ComponentAction
  plan?: Schemas.ComponentPlan
  running: boolean
  onClose: () => void
  onStart: (plan: Schemas.ComponentPlan) => void
  onCheck?: () => void
  /** The form of a first install, which has no changes to check yet. */
  first?: boolean
  onEdit?: () => void
  onRemove?: () => void
}) {
  const t = useT()
  if (plan?.done)
    return (
      <Button size="sm" onClick={onClose}>
        {t("common.close")}
      </Button>
    )
  const [cancel, start] = footerLabels(action, running, plan)
  const recovered = !running && recoveredOutside(plan)
  return (
    <>
      <Button variant={recovered ? "default" : "ghost"} size="sm" onClick={onClose}>
        {t(cancel)}
      </Button>
      {onRemove ? (
        <Button variant="outline" size="sm" onClick={onRemove}>
          {t("settings.removeCommand")}
        </Button>
      ) : null}
      {onEdit ? (
        <Button variant="outline" size="sm" onClick={onEdit}>
          {t("components.changeValues")}
        </Button>
      ) : null}
      {onCheck ? (
        <Button size="sm" onClick={onCheck}>
          {t(first ? "components.next" : "components.check")}
        </Button>
      ) : (
        <StartButton
          install={action === "install"}
          plan={plan}
          running={running}
          label={t(start)}
          onStart={onStart}
        />
      )}
    </>
  )
}

function StartButton({
  install,
  plan,
  running,
  label,
  onStart,
}: {
  install: boolean
  plan?: Schemas.ComponentPlan
  running: boolean
  label: string
  onStart: (plan: Schemas.ComponentPlan) => void
}) {
  return (
    <Button
      size="sm"
      variant={install ? (recoveredOutside(plan) ? "outline" : "default") : "destructive"}
      disabled={!plan || running}
      loading={running}
      onClick={() => plan && onStart(plan)}
    >
      {label}
    </Button>
  )
}

function PlanBody({
  name,
  plan,
  onTakeOver,
}: {
  name: string
  plan: Schemas.ComponentPlan
  onTakeOver?: (write: Schemas.ObjectWrite) => void
}) {
  const t = useT()
  const singleFailure = singleChartFailure(plan)
  return (
    <div className="flex flex-col gap-5">
      {plan.done ? (
        <Alert variant="info" role="status">
          <AlertDescription>
            {plan.action === "install" ? t("components.installed") : t("components.removed")}
          </AlertDescription>
        </Alert>
      ) : null}
      <InputsReview secrets={plan.secrets} />
      {plan.warnings.map((warning) => (
        <Alert key={`${warning.type}/${warning.component}`} variant="warn" role="note">
          <AlertDescription>
            {warning.type === "untested" ? t("components.untested", warning.component) : null}
            {warning.type === "privileged"
              ? t("components.privileged", warning.component, warning.level)
              : null}
            {warning.type === "someNodes"
              ? t(
                  "components.someNodes",
                  warning.component,
                  warning.others.join(", "),
                  warning.selected,
                )
              : null}
            {warning.type === "restarts" ? (
              <>
                {t("components.restarts", warning.component)}
                <ul className="mt-2 flex flex-col gap-1">
                  {warning.databases.map((d) => (
                    <li key={`${d.namespace}/${d.name}`}>
                      <span translate="no">{`${d.namespace}/${d.name}`}</span>
                      {d.members <= 1 ? (
                        <span className="text-muted-foreground">
                          {`${t("common.sep")}${t("components.restartStops")}`}
                        </span>
                      ) : null}
                    </li>
                  ))}
                </ul>
              </>
            ) : null}
            {warning.type === "unchanged" ? (
              <>
                {t("components.unchanged", warning.component)}
                <YamlBlock yaml={warning.values} label={warning.component} className="mt-2" />
              </>
            ) : null}
          </AlertDescription>
        </Alert>
      ))}
      <section className="flex flex-col gap-2">
        {singleFailure ? null : (
          <h3 className="type-meta font-medium text-muted-foreground">{t("components.steps")}</h3>
        )}
        <ol className="flex flex-col">
          {plan.steps.map((step) => (
            <Step
              key={step.id}
              step={step}
              singleFailure={singleFailure}
              removing={plan.action === "remove" ? name : undefined}
              onTakeOver={onTakeOver}
            />
          ))}
        </ol>
      </section>
      {plan.checks.length > 0 ? (
        <section className="flex flex-col gap-2">
          <h3 className="type-meta font-medium text-muted-foreground">{t("components.checks")}</h3>
          <ul className="flex flex-col gap-2">
            {plan.checks.map((check) => (
              <Check key={`${check.component}/${check.name}`} check={check} />
            ))}
          </ul>
        </section>
      ) : null}
      {plan.leftovers.length > 0 ? (
        <section className="flex flex-col gap-2">
          <h3 className="type-meta font-medium text-muted-foreground">
            {t("components.leftovers")}
          </h3>
          <p className="text-pretty text-muted-foreground">{t("components.leftoversWhy")}</p>
          <ul className="flex flex-col gap-1 font-mono text-sm" translate="no">
            {plan.leftovers.map((item) => (
              <li key={item}>{item}</li>
            ))}
          </ul>
        </section>
      ) : null}
    </div>
  )
}

/** In a removal, a step that applies writes another component again without the values of the
 * one removed. */
function Step({
  step,
  singleFailure,
  removing,
  onTakeOver,
}: {
  step: Schemas.ComponentStep
  singleFailure: boolean
  removing?: string
  onTakeOver?: (write: Schemas.ObjectWrite) => void
}) {
  const t = useT()
  const rewrite = removing !== undefined && step.writes.some((w) => w.op === "apply")
  return (
    <li className="flex flex-col gap-2 border-t border-rule py-3 first:border-t-0">
      <StepHeading step={step} singleFailure={singleFailure} />
      {rewrite ? (
        <p className="text-pretty text-muted-foreground">{t("components.rewrite", removing)}</p>
      ) : null}
      {step.chart ? <ChartState chart={step.chart} /> : null}
      <ul className="flex flex-col gap-1">
        {step.writes.map((write) => {
          const label = `${write.kind}/${write.name}`
          return (
            <li key={`${write.namespace ?? ""}/${label}`} className="flex flex-col gap-1">
              {write.yaml ? (
                <details>
                  <summary className="cursor-pointer text-sm">
                    <Written write={write} removal={removing !== undefined} />
                  </summary>
                  <YamlBlock yaml={write.yaml} label={label} className="mt-2" />
                </details>
              ) : (
                <span className="text-sm">
                  <Written write={write} removal={removing !== undefined} />
                </span>
              )}
              {write.warnings?.length ? (
                <ul className="flex flex-col gap-1">
                  <KubeWarnings objects={[write]} />
                </ul>
              ) : null}
              <Conflicts write={write} onTakeOver={onTakeOver} />
            </li>
          )
        })}
      </ul>
    </li>
  )
}

function StepHeading({
  step,
  singleFailure,
}: {
  step: Schemas.ComponentStep
  singleFailure: boolean
}) {
  const t = useT()
  const chart = step.chart
  const failure = chart?.job?.failure
  const outside = chart?.deployedOutside
  const cause = failure ? t(`components.chart.failure.${failure}`) : step.message
  const summary = outside ? t("components.chart.outside") : cause
  return (
    <>
      <div className="flex items-center justify-between gap-3">
        {singleFailure ? (
          <p className="font-medium">{summary}</p>
        ) : (
          <span className="min-w-0 font-medium" translate="no">
            {step.component}
            {step.component === step.release ? null : t("common.sep") + step.release}
          </span>
        )}
        {outside ? (
          <StatusPill health="warn" size="sm">
            {t("components.chart.incomplete")}
          </StatusPill>
        ) : (
          <StatusPill health={health[step.state]} size="sm">
            {t(`components.state.${step.state}`)}
          </StatusPill>
        )}
      </div>
      {singleFailure ? null : <StepMessage message={summary} />}
      <WaitsFor awaited={step.waitsFor} />
    </>
  )
}

/** The object that a step or check in progress waits for. */
function WaitsFor({ awaited }: { awaited?: Schemas.Awaited | null }) {
  const t = useT()
  if (!awaited) return null
  const what = [kindName(t, awaited.kind), awaited.name].filter(Boolean).join(" ")
  return (
    <p className="type-meta break-words text-muted-foreground">{t("components.waitsFor", what)}</p>
  )
}

function StepMessage({ message }: { message?: string | null }) {
  return message ? <p className="text-pretty text-destructive">{message}</p> : null
}

/** The last installer attempt and the live release can disagree after a manual recovery. */
function ChartState({ chart }: { chart: Schemas.ChartState }) {
  const { t, locale } = useI18n()
  const { job, release } = chart
  return (
    <div className="flex flex-col gap-3">
      {job?.failedAt ? (
        <p className="type-meta text-muted-foreground">{formatTime(job.failedAt, locale)}</p>
      ) : null}
      <dl className="grid grid-cols-pairs gap-x-4 gap-y-1 type-meta">
        {job && !job.failure ? (
          <>
            <dt className="text-muted-foreground">{t("components.chart.job")}</dt>
            <dd className="font-mono break-all" translate="no">
              {job.name}
            </dd>
          </>
        ) : null}
        {chart.deployedOutside && job?.failure ? (
          <>
            <dt className="text-muted-foreground">{t("components.chart.job")}</dt>
            <dd>{t(`components.chart.failure.${job.failure}`)}</dd>
          </>
        ) : null}
        <ReleaseStatus release={release} />
        {chart.workloads > 0 ? (
          <>
            <dt className="text-muted-foreground">{t("components.chart.workloads")}</dt>
            <dd>{t("components.chart.ready", chart.readyWorkloads, chart.workloads)}</dd>
          </>
        ) : null}
      </dl>
      <DocsLink page="cluster/components" anchor={t("components.chart.anchor")}>
        {t("components.chart.help")}
      </DocsLink>
    </div>
  )
}

function ReleaseStatus({ release }: { release: Schemas.ChartState["release"] }) {
  const { t, locale } = useI18n()
  if (!release) return null
  const status =
    release.status === "failed"
      ? t("components.state.failed")
      : release.status === "deployed"
        ? t("components.chart.deployed")
        : release.status
  return (
    <>
      <dt className="text-muted-foreground">{t("components.chart.release")}</dt>
      <dd>
        {t("components.chart.revision", release.revision)}
        {t("common.sep")}
        {status}
        {release.changedAt
          ? `${t("common.sep")}${t("components.chart.changedAt", formatTime(release.changedAt, locale))}`
          : null}
      </dd>
    </>
  )
}

/** The take-over of every field a write conflicts on. */
const takenOver = (write: Schemas.ObjectWrite): Schemas.TakeOver => ({
  kind: write.kind,
  name: write.name,
  namespace: write.namespace,
  fields: (write.conflicts ?? []).map((c) => c.field),
})

/** The fields of a write that other tools own with other values: the step fails until the person
 * takes them over, and a controller writes its fields back. */
function Conflicts({
  write,
  onTakeOver,
}: {
  write: Schemas.ObjectWrite
  onTakeOver?: (write: Schemas.ObjectWrite) => void
}) {
  const t = useT()
  const conflicts = write.conflicts ?? []
  if (conflicts.length === 0) return null
  const controllers = [...new Set(conflicts.filter((c) => c.controller).map((c) => c.manager))]
  return (
    <div className="flex flex-col gap-3 rounded-lg border p-3">
      <p className="text-pretty">
        {t(write.takeOver ? "components.takingOver" : "components.conflicts")}
      </p>
      <ul className="flex flex-col gap-3">
        {conflicts.map((conflict) => (
          <li key={conflict.field} className="flex flex-col gap-2">
            <p className="text-sm">
              <span className="font-mono break-all" translate="no">
                {conflict.field}
              </span>
              <span className="ml-2 type-meta text-muted-foreground">
                {t("components.conflictOwner", conflict.manager)}
              </span>
            </p>
            <div className="grid gap-2 sm:grid-cols-2">
              {conflict.now ? (
                <ConflictValue label={t("components.conflictNow")} yaml={conflict.now} />
              ) : null}
              {conflict.zeabur ? (
                <ConflictValue label={t("components.conflictZeabur")} yaml={conflict.zeabur} />
              ) : null}
            </div>
          </li>
        ))}
      </ul>
      {controllers.length > 0 ? (
        <Alert variant="warn" role="note">
          <AlertDescription>
            {t("components.conflictController", controllers.join(", "))}
          </AlertDescription>
        </Alert>
      ) : null}
      {!write.takeOver && onTakeOver ? (
        <div>
          <Button variant="outline" size="sm" onClick={() => onTakeOver(write)}>
            {t("components.takeOver")}
          </Button>
        </div>
      ) : null}
    </div>
  )
}

function ConflictValue({ label, yaml }: { label: string; yaml: string }) {
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <span className="type-meta text-muted-foreground">{label}</span>
      <YamlBlock yaml={yaml} label={label} />
    </div>
  )
}

function Written({ write, removal }: { write: Schemas.ObjectWrite; removal: boolean }) {
  const t = useT()
  return (
    <>
      {removal ? (
        <span className="mr-2 type-meta text-muted-foreground">
          {t(`components.op.${write.op}`)}
        </span>
      ) : null}
      <span>{kindName(t, write.kind)}</span>{" "}
      <span className="font-mono break-all" translate="no">
        {write.name}
      </span>
      {write.namespace ? (
        <span className="ml-2 type-meta text-muted-foreground" translate="no">
          {write.namespace}
        </span>
      ) : null}
    </>
  )
}

/** A check's timeout counts from when it starts to wait: a component's checks start once its own
 * steps are ready, while the steps after it still wait. */
function Check({ check }: { check: Schemas.ComponentCheck }) {
  const t = useT()
  const waiting = check.state === "waiting"
  const [waitingSince, setWaitingSince] = useState<number>()
  useEffect(() => {
    if (waiting && waitingSince === undefined) setWaitingSince(Date.now())
  }, [waiting, waitingSince])
  const now = useNow(5_000, waiting)
  const late =
    waiting && waitingSince !== undefined && now - waitingSince > check.timeoutSeconds * 1000
  return (
    <li className="flex flex-col gap-1">
      <div className="flex items-center gap-3">
        <span className="min-w-0 flex-1 font-mono text-sm" translate="no">
          {check.name}
        </span>
        <StatusPill health={health[check.state]} size="sm">
          {t(`components.state.${check.state}`)}
        </StatusPill>
      </div>
      {check.message ? (
        <p className="type-meta text-pretty break-words text-destructive" translate="no">
          {check.message}
        </p>
      ) : null}
      <WaitsFor awaited={check.waitsFor} />
      {late || check.state === "failed" ? (
        <p className="type-meta text-pretty text-muted-foreground">{check.advice}</p>
      ) : null}
    </li>
  )
}
