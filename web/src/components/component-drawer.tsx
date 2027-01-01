// One component in one drawer: what it does and how it is, its settings, and the button that
// installs, updates or changes it.
import { useMutation, useQuery } from "@tanstack/react-query"
import { Link, useSearch } from "@tanstack/react-router"
import { useRef, useState, type ReactNode } from "react"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import CaretRightIcon from "~icons/ph/caret-right"

import { isStatus, type Schemas, toProblem } from "@/api/client"
import { clusterGapsQuery } from "@/api/queries/gaps"
import { componentPlanQuery } from "@/api/queries/components"
import { planComponent } from "@/api/zeabur"
import { progressQuery, useComponentEntries, useSummaryOf } from "@/components/component-entries"
import { ComponentFacts, ManagedElsewhere } from "@/components/component-facts"
import {
  keepEdits,
  isOtherRefused,
  MainInputs,
  suggestedDraft,
  OtherInputs,
} from "@/components/component-inputs"
import {
  ChangedSettings,
  Conflicts,
  ProgressNotice,
  LogsLink,
  NotReady,
  UpgradeWarning,
  Warnings,
} from "@/components/component-notices"
import { Leftovers, RemovalDialog } from "@/components/component-removal"
import { ComponentSteps } from "@/components/component-steps"
import { ComponentUsers } from "@/components/component-users"
import { DocsLink } from "@/components/docs-link"
import { LoadingRows } from "@/components/page"
import { DetailsDisclosure } from "@/components/refused"
import { Problem } from "@/components/problem"
import { Entry, Sheet } from "@/components/section"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import {
  dismissInstall,
  type Install,
  installOf,
  installs,
  isRunning,
  localPlan,
  settingsLocked,
  settingsVersions,
  startInstall,
} from "@/model/installs"
import { savedAnswers } from "@/model/install-answers"
import { buttonOf } from "@/model/component-button"
import {
  type ComponentEntry,
  notHere,
  progressTitle,
  securityComponents,
} from "@/model/component-list"
import {
  conflictsOf,
  isChanged,
  isMissing,
  isBegun,
  isUpgrade,
  needsDecision,
  type Next,
  nextOf,
  takeOverOf,
  touchesOthers,
  upgradesOf,
  waitsForUpgrade,
  type Values,
  warningsOf,
} from "@/model/component-plan"
import { updateOf } from "@/model/component-state"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"

type Plan = Schemas.ComponentPlan

export function ComponentDrawer({ id, onClose }: { id: string; onClose: () => void }) {
  const { entries, error } = useComponentEntries()
  // Closing forgets an install that ended; one that runs goes on.
  const close = () => {
    dismissInstall(id)
    onClose()
  }
  const entry = entries?.find((e) => e.component.id === id)
  if (entries && entry) return <Opened entry={entry} entries={entries} onClose={close} />
  return (
    <Frame title={id} onClose={close}>
      <Unread error={error} loading={!entries} />
    </Frame>
  )
}

/** Why there is no component to show: it could not be read, or Zeabur has no copy of the catalog. */
function Unread({ error, loading }: { error: Error | null; loading: boolean }) {
  const t = useT()
  if (error) return <Problem error={error} />
  if (loading) return <LoadingRows label={t("common.loading")} rows={3} />
  return (
    <Sheet>
      <Entry health="warn" title={t("components.catalogUnreachable")}>
        <p className="text-pretty text-secondary">{t("components.catalogUnaffected")}</p>
      </Entry>
    </Sheet>
  )
}

function Frame({
  title,
  footer,
  onClose,
  children,
}: {
  title: string
  footer?: ReactNode
  onClose: () => void
  children: ReactNode
}) {
  const t = useT()
  return (
    <Drawer
      open
      onOpenChange={(open) => (open ? undefined : onClose())}
      size="md"
      title={title}
      closeLabel={t("common.close")}
      footer={footer}
    >
      <div className="flex flex-col gap-6">{children}</div>
    </Drawer>
  )
}

const canManage = (entry: ComponentEntry, job?: Install) =>
  (job || !notHere(entry)) && buttonOf(entry.installed?.installation) !== undefined

/** A review belongs to the draft. A server read replaces only a run that ended before it. */
function useCurrentPlan(entry: ComponentEntry, checked: Plan | undefined) {
  const {
    component: { id },
    installed,
  } = entry
  const { job, install, focus } = useJob(id)
  const manageable = canManage(entry, job)
  const { data, dataUpdatedAt, error, isLoading, refetch } = useQuery({
    ...progressQuery(id),
    enabled: manageable && !isRunning(job),
  })
  // Someone installed it without Zeabur, and Zeabur refuses to change it.
  const foreign = installed?.installation?.source === "other" && isStatus(error, 409)
  const review = settingsLocked(install) ? undefined : checked
  const plan = review ?? localPlan(install, dataUpdatedAt) ?? data
  return {
    job,
    install,
    focus,
    plan,
    foreign,
    manageable,
    loading: isLoading,
    error: foreign ? null : error,
    refetch,
  }
}

function useDraft(
  id: string,
  focus: string | undefined,
  install: Install | undefined,
  plan: Plan | undefined,
) {
  const [edited, setEdited] = useState(() =>
    install ? { values: install.values, base: install.base } : undefined,
  )
  // The finished plan holds the saved settings. Start any further edits without the submitted keys.
  if (install?.plan.done && edited?.base !== install.plan)
    setEdited({ values: {}, base: install.plan })
  const base = edited?.base ?? plan
  const setDraft = (values: Values, from = base) => {
    if (from) setEdited({ values, base: from })
  }
  const value = useSuggestion(id, focus, edited === undefined)
  const saved = savedOf(id, install, base)
  const draft = edited?.values ?? saved.values ?? suggestedDraft(base, id, focus, value)
  return { base, draft, setDraft, again: saved.again }
}

/** The answers of an install that another page started. This tab still has those of its own. */
const savedOf = (id: string, install: Install | undefined, plan: Plan | undefined) =>
  (plan && !install && savedAnswers(id, plan)) || { values: undefined, again: false }

function useSuggestion(id: string, focus: string | undefined, enabled: boolean) {
  const gaps = useQuery({
    ...clusterGapsQuery,
    enabled: Boolean(focus) && enabled,
    staleTime: 0,
  })
  const match = gaps.data?.items.find(
    ({ fix }) => fix.type === "reviewSetting" && fix.component === id && fix.input === focus,
  )?.fix
  return gaps.isSuccess && gaps.isFetchedAfterMount && match?.type === "reviewSetting"
    ? match.value
    : undefined
}

const changedBase = (base: Plan | undefined, error?: Error | null) =>
  error && toProblem(error).summary.key === "problem.summary.componentSettingsChanged"
    ? base
    : undefined

/** Why the last run stopped, until the component is done after all. */
const stoppedBy = (job: Install | undefined, plan: Plan | undefined) =>
  plan?.done ? undefined : job?.error

/** Check the draft before applying it. */
function useInstall(entry: ComponentEntry) {
  const { component, installed } = entry
  const { id, displayName: name } = component
  // The last plan checked, and what the person let Zeabur take over in it.
  const [checked, setChecked] = useState<{ plan: Plan; takeOver: Schemas.TakeOver[] }>()
  const current = useCurrentPlan(entry, checked?.plan)
  const { job, install, focus, plan } = current
  const { base: original, draft, setDraft, again } = useDraft(id, focus, install, plan)
  const base = isRunning(install) ? plan : original
  const next = plan && nextOf(plan, installed, { changed: isChanged(plan, draft) })
  const check = useMutation({
    mutationFn: ({
      base,
      values,
      takeOver,
    }: Pick<Install, "values" | "takeOver" | "change"> & { base: Plan; reviewOnly?: boolean }) =>
      planComponent(id, {
        action: "install",
        values,
        takeOver,
        settingsVersions: settingsVersions(base),
      }),
    onSuccess: (next, request) => {
      dismissInstall(id)
      if (!request.reviewOnly && next.next && !needsDecision(next, plan)) {
        setChecked(undefined)
        startInstall({ id, name, action: "install", ...request }, next)
      } else setChecked({ plan: next, takeOver: request.takeOver })
    },
  })
  /** Plans with the values as they are, and starts when the plan asks for nothing new. */
  const submit = (seen: Plan) => {
    const taken = checked?.takeOver ?? install?.takeOver ?? []
    setDraft(draft)
    setChecked({ plan: seen, takeOver: taken })
    check.mutate({
      base: base ?? seen,
      change: next && changeButtons[next],
      values: draft,
      reviewOnly: !seen.next && conflictsOf(seen).length === 0,
      takeOver: [...taken, ...takeOverOf(conflictsOf(seen))],
    })
  }
  const review = (current: Plan, values: Values) => {
    setDraft(values, current)
    setChecked({ plan: current, takeOver: [] })
    check.mutate({ base: current, values, takeOver: [], reviewOnly: true })
  }
  const retry = () => {
    if (current.error) return () => void current.refetch()
    if (!install?.unread && !check.error) return undefined
    return plan ? () => review(base ?? plan, draft) : () => void current.refetch()
  }
  const error = [check.error, stoppedBy(job, plan), current.error].find(Boolean)
  return {
    job,
    plan,
    progress: job?.action === "remove" ? job.plan : plan,
    changed: useChanged(id, changedBase(base, error), job),
    review,
    next,
    retry: retry(),
    focus,
    foreign: current.foreign,
    manageable: current.manageable,
    draft,
    setDraft,
    again,
    submit,
    loading: current.loading,
    checking: check.isPending,
    // An installed component that misses a value says so at once.
    tried: Boolean(checked ?? installed?.installation),
    error,
  }
}

/** The settings the person edited, and what the cluster holds since somebody else changed them. */
function useChanged(id: string, base: Plan | undefined, job: Install | undefined) {
  const current = useQuery({
    ...componentPlanQuery(id, { action: "install" }),
    enabled: base !== undefined,
    staleTime: 0,
    refetchOnWindowFocus: false,
  })
  return base && { base, current, saved: Boolean(job?.written?.length) }
}

/** What this tab last installed or removed, and its install if that was the last. */
function useJob(id: string) {
  const search = useSearch({ from: "/cluster/components", shouldThrow: false })
  const focus = search?.component === id ? search.input : undefined
  const job = installOf(installs.useValue(), id)
  const [finished] = useState(() =>
    focus && job?.plan.done && !isRunning(job) && !job.error ? job : undefined,
  )
  return { job, focus, install: job !== finished && job?.action === "install" ? job : undefined }
}

type Installing = ReturnType<typeof useInstall>

function Opened({
  entry,
  entries,
  onClose,
}: {
  entry: ComponentEntry
  entries: ComponentEntry[]
  onClose: () => void
}) {
  const { component } = entry
  const install = useInstall(entry)
  const { plan, draft, tried } = install
  const [other, setOther] = useState(false)
  const [removing, setRemoving] = useState(false)
  const title = component.displayName
  if (plan && other)
    return (
      <OtherSettings
        title={title}
        plan={plan}
        draft={draft}
        tried={tried}
        onBack={() => setOther(false)}
        onApply={(values) => {
          install.setDraft(values)
          setOther(false)
        }}
        onClose={onClose}
      />
    )
  const running = new Set(
    entries.filter((e) => e.installed?.installation).map((e) => e.component.id),
  )
  return (
    <>
      <Frame
        title={title}
        onClose={onClose}
        footer={
          install.manageable && !install.foreign ? (
            <Footer
              entry={entry}
              install={install}
              calm={plan !== undefined && !touchesOthers(plan, component.id, running)}
              onRemove={() => setRemoving(true)}
            />
          ) : undefined
        }
      >
        <Body
          entry={entry}
          install={install}
          nameOf={(id) => entries.find((e) => e.component.id === id)?.component.displayName ?? id}
          onOther={() => setOther(true)}
          onClose={onClose}
        />
      </Frame>
      {removing ? (
        <RemovalDialog component={component} onClose={() => setRemoving(false)} onStart={onClose} />
      ) : null}
    </>
  )
}

function Body({
  entry,
  install,
  nameOf,
  onOther,
  onClose,
}: {
  entry: ComponentEntry
  install: Installing
  nameOf: (id: string) => string
  onOther: () => void
  onClose: () => void
}) {
  const { component } = entry
  const plan = settingsLocked(install.job) ? undefined : install.plan
  const installation = entry.installed?.installation
  const warnings = warningsOf(plan, installation !== undefined)
  const fields = useRef<HTMLDivElement>(null)
  const openSettings = () => {
    const input =
      fields.current?.querySelector<HTMLElement>('[aria-invalid="true"]') ??
      fields.current?.querySelector<HTMLElement>(
        'input:enabled, textarea:enabled, [role="combobox"]',
      )
    if (input && plan && !isOtherRefused(plan, install.draft)) input.focus()
    else onOther()
  }
  return (
    <>
      <Standing entry={entry} install={install} onSettings={openSettings} nameOf={nameOf} />
      <Purpose component={component} />
      {installation ? <InPlace installation={installation} foreign={install.foreign} /> : null}
      <Warnings warnings={warnings} component={component} nameOf={nameOf} />
      <div ref={fields} className="contents">
        <Settings install={install} />
      </div>
      {installation ? <InUse id={component.id} onClose={onClose} /> : null}
      <ComponentFacts entry={entry} plan={install.plan} warnings={warnings} />
      <Links component={component} onOther={plan && onOther} />
    </>
  )
}

function Links({ component, onOther }: { component: Schemas.Component; onOther?: () => void }) {
  const t = useT()
  return (
    <div className="flex flex-wrap gap-2">
      <a
        href={component.homepage}
        target="_blank"
        rel="noreferrer noopener"
        className={buttonVariants({ variant: "ghost", size: "sm" })}
      >
        {t("components.detail.homepage")}
        <ArrowSquareOutIcon aria-hidden="true" />
        <span className="sr-only">{t("settings.opensInNewTab")}</span>
      </a>
      {onOther ? (
        <Button variant="ghost" size="sm" onClick={onOther}>
          {t("components.other")}
        </Button>
      ) : null}
    </div>
  )
}

/** What the component does now: the page with what it found, or the services that use it. */
function InUse({ id, onClose }: { id: string; onClose: () => void }) {
  const t = useT()
  if (!securityComponents.includes(id)) return <ComponentUsers id={id} />
  return (
    <Sheet>
      <div className="flex min-h-14 items-center gap-3 px-5 py-2.5 type-body">
        <span className="min-w-0 flex-1 text-main">{t("findings.inTab")}</span>
        <Link
          to="/cluster/security"
          onClick={onClose}
          className={buttonVariants({ variant: "ghost", size: "sm" })}
        >
          {t("components.view")}
        </Link>
      </div>
    </Sheet>
  )
}

/** Who manages an installed component, when Zeabur does not. */
function InPlace({
  installation,
  foreign,
}: {
  installation: Schemas.Installation
  foreign: boolean
}) {
  return foreign || buttonOf(installation) === undefined ? (
    <ManagedElsewhere installation={installation} />
  ) : null
}

/** What is wrong, under way or to decide; nothing for a component that is fine. */
function Standing({
  entry: { installed, component },
  install: { job, progress, plan, error, changed, draft },
  onSettings,
  nameOf,
}: {
  entry: ComponentEntry
  install: Installing
  onSettings: () => void
  nameOf: (id: string) => string
}) {
  if (changed) return <ChangedSettings {...changed} draft={draft} />
  return (
    <>
      <Refusals plan={plan} error={error} written={job?.written} />
      <Progress
        job={job}
        plan={progress}
        installed={installed}
        name={component.displayName}
        onSettings={onSettings}
        nameOf={nameOf}
      />
      {installed?.word === "down" ? <Down workload={installed.down} /> : null}
      {plan && !settingsLocked(job) ? (
        <Conflicts writes={conflictsOf(plan)} optional={Boolean(installed?.installation)} />
      ) : null}
    </>
  )
}

/** What keeps the plan from running: the steps an update needs first, else the error. */
function Refusals({
  plan,
  error,
  written,
}: Pick<Installing, "plan" | "error"> & Pick<Install, "written">) {
  const problem = error && toProblem(error)
  const denied = problem && readRefused(problem, written)
  if (denied) return <DeniedRead denied={denied} />
  return (
    <>
      {upgradesOf(plan, problem).map((summary) => (
        <UpgradeWarning key={summary.key} summary={summary} />
      ))}
      {problem && !isUpgrade(problem) ? (
        <Problem
          error={error}
          problem={{ ...problem, applied: [...(written ?? []), ...(problem.applied ?? [])] }}
        />
      ) : null}
    </>
  )
}

function readRefused(problem: ReturnType<typeof toProblem>, written: Install["written"]) {
  const denied = problem.denied
  return denied &&
    !written?.length &&
    !problem.applied?.length &&
    !problem.unknown &&
    ["get", "list"].includes(denied.verb)
    ? denied
    : undefined
}

function DeniedRead({ denied }: { denied: Schemas.Denied }) {
  const t = useT()
  return (
    <Sheet>
      <Entry health="warn" title={t("components.word.unread")}>
        <p>{t("refused.ask")}</p>
        <DetailsDisclosure label={t("components.details")}>
          <p className="type-meta wrap-anywhere" translate="no">
            {denied.verb} {[denied.resource, denied.group].filter(Boolean).join(".")}{" "}
            {[denied.namespace, denied.name].filter(Boolean).join("/")}
          </p>
        </DetailsDisclosure>
      </Entry>
    </Sheet>
  )
}

function Purpose({ component }: { component: Schemas.Component }) {
  const t = useT()
  const summary = useSummaryOf()(component)
  const { unsupported } = component
  return (
    <div className="flex flex-col gap-2 type-body text-pretty">
      <p className="text-main">{summary}</p>
      {unsupported ? (
        <p className="text-secondary">{t(`components.unsupported.${unsupported}`)}</p>
      ) : null}
    </div>
  )
}

function Settings({ install }: { install: Installing }) {
  const t = useT()
  const { job, plan, draft, tried } = install
  if (!plan) return install.loading ? <PlanLoading /> : null
  if (settingsLocked(job)) return null
  const refused = tried && isMissing(plan)
  return (
    <>
      {install.again ? (
        <p className="type-body text-pretty text-secondary">{t("components.enterAgain")}</p>
      ) : null}
      {refused && isOtherRefused(plan, draft) ? (
        <p className="type-body text-pretty text-destructive">{t("components.otherRefused")}</p>
      ) : null}
      <MainInputs
        focus={install.focus}
        fields={plan}
        values={draft}
        checked={tried}
        onChange={install.setDraft}
      />
    </>
  )
}

function PlanLoading() {
  const t = useT()
  return <LoadingRows label={t("plan.planning")} rows={2} />
}

/** The install or removal of this tab: its steps while it runs, why it stopped, or what a removal
 * left. */
function Progress({
  job,
  plan,
  installed,
  name,
  onSettings,
  nameOf,
}: {
  job: Install | undefined
  plan: Plan | undefined
  installed: ComponentEntry["installed"]
  name: string
  onSettings: () => void
  nameOf: (id: string) => string
}) {
  const t = useT()
  if (!plan || waitsForUpgrade(plan)) return null
  const title = progressTitle(
    t,
    { ...plan.progress, change: job?.change },
    name,
    installed?.installation,
  )
  return (
    <>
      <ProgressNotice plan={plan} title={title} onSettings={onSettings} />
      {plan.steps.length > 1 || plan.checks.length ? (
        <ComponentSteps plan={plan} summary={{ title, nameOf }} />
      ) : null}
      {plan.action === "remove" && plan.done ? <Leftovers items={plan.leftovers} /> : null}
    </>
  )
}

function Down({ workload }: { workload: Schemas.ObjectReference | undefined }) {
  const t = useT()
  return (
    <Sheet>
      <Entry
        health="fail"
        title={t("components.word.down")}
        action={workload ? <LogsLink workload={workload} /> : null}
      >
        {workload ? (
          <p className="text-secondary">
            <NotReady workload={workload} />
          </p>
        ) : null}
      </Entry>
    </Sheet>
  )
}

/** The values as YAML and the steps an install takes. */
function OtherSettings({
  title,
  plan,
  draft,
  tried,
  onBack,
  onApply,
  onClose,
}: {
  title: string
  plan: Plan
  draft: Values
  tried: boolean
  onBack: () => void
  onApply: (values: Values) => void
  onClose: () => void
}) {
  const t = useT()
  const [values, setValues] = useState(draft)
  const apply = () => onApply(values)
  return (
    <Frame title={title} onClose={onClose} footer={<OtherFooter onBack={onBack} onApply={apply} />}>
      <OtherInputs fields={plan} values={values} checked={tried} onChange={setValues} />
      <Collapsible>
        <CollapsibleTrigger variant="disclosure">
          <CaretRightIcon aria-hidden="true" />
          {t("components.installSteps")}
        </CollapsibleTrigger>
        <CollapsibleContent>
          <div className="pt-3">
            <ComponentSteps plan={plan} />
          </div>
        </CollapsibleContent>
      </Collapsible>
      <DocsLink page="cluster/components" anchor={t("components.gitopsAnchor")}>
        {t("components.gitops")}
      </DocsLink>
    </Frame>
  )
}

function OtherFooter({ onBack, onApply }: { onBack: () => void; onApply: () => void }) {
  const t = useT()
  return (
    <>
      <Button variant="ghost" size="sm" className="mr-auto" onClick={onBack}>
        {t("components.back")}
      </Button>
      <Button size="sm" onClick={onApply}>
        {t("components.useSettings")}
      </Button>
    </>
  )
}

const changeButtons: Partial<Record<Next, Install["change"]>> = {
  save: "applyChanges",
  applyChanges: "applyChanges",
  update: "update",
}

const labels: Record<Exclude<Next, "update">, Parameters<ReturnType<typeof useT>>[0]> = {
  install: "settings.installCommand",
  review: "components.review",
  takeOver: "components.takeOver",
  continue: "components.continue",
  applyChanges: "components.applyChanges",
  save: "components.save",
}

type FooterProps = {
  entry: ComponentEntry
  install: Installing
  /** Installing it changes nothing that runs now. */
  calm: boolean
  onRemove: () => void
}

function Footer(props: FooterProps) {
  const { job } = props.install
  if (props.install.changed)
    return <KeepChanges {...props.install} changed={props.install.changed} />
  if (settingsLocked(job)) return <Running />
  return (
    <>
      <RemoveOrNote {...props} />
      <NextStep {...props} />
    </>
  )
}

function KeepChanges({
  changed: { base, current },
  draft,
  review,
}: Pick<Installing, "draft" | "review"> & { changed: NonNullable<Installing["changed"]> }) {
  const t = useT()
  const { data, isFetching, isError, refetch } = current
  if (isError)
    return (
      <Button size="sm" loading={isFetching} onClick={() => void refetch()}>
        {t("common.retry")}
      </Button>
    )
  return (
    <Button
      size="sm"
      loading={isFetching}
      disabled={isFetching || !data}
      onClick={() => data && review(data, keepEdits(base, draft, data))}
    >
      {t("components.keepChanges")}
    </Button>
  )
}

function Running() {
  const t = useT()
  return (
    <p className="mr-auto flex items-center gap-2 type-body text-secondary" role="status">
      <StatusDot health="progress" />
      {t("components.canClose")}
    </p>
  )
}

function NextStep({ entry, install: { plan, next, submit, checking, retry } }: FooterProps) {
  const t = useT()
  if (retry)
    return (
      <Button size="sm" loading={checking} disabled={checking} onClick={retry}>
        {t("common.retry")}
      </Button>
    )
  if (!plan || !next) return null
  const installation = entry.installed?.installation
  const update = installation && updateOf(installation)
  return (
    <Button size="sm" loading={checking} disabled={checking} onClick={() => submit(plan)}>
      {next === "update" ? t("components.updateTo", update ?? "") : t(labels[next])}
    </Button>
  )
}

/** Removal of what is there, else what installing does to the rest. */
function RemoveOrNote({ entry, install: { plan }, calm, onRemove }: FooterProps) {
  const t = useT()
  if (entry.installed?.installation || (plan && isBegun(plan)))
    return (
      <Button variant="secondary-destructive" size="sm" className="mr-auto" onClick={onRemove}>
        {t("settings.removeCommand")}
      </Button>
    )
  return calm ? <p className="mr-auto type-meta text-secondary">{t("components.calm")}</p> : null
}
