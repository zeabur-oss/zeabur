// One component in one drawer: what it does and how it is, its settings, and the button that
// installs, updates or changes it.
import { useMutation, useQuery } from "@tanstack/react-query"
import { Link, useSearch } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import CaretRightIcon from "~icons/ph/caret-right"

import { isStatus, type Schemas, toProblem } from "@/api/client"
import { clusterGapsQuery, componentPlanQuery } from "@/api/queries"
import { planComponent } from "@/api/zeabur"
import { useComponentEntries, useSummaryOf } from "@/components/component-entries"
import { ComponentFacts, ManagedElsewhere } from "@/components/component-facts"
import {
  keepEdits,
  isOtherRefused,
  MainInputs,
  suggestedDraft,
  OtherInputs,
} from "@/components/component-inputs"
import {
  CatalogCopy,
  ChangedSettings,
  Conflicts,
  Failures,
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
import { Problem } from "@/components/problem"
import { Entry, Sheet } from "@/components/section"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import {
  dismissInstall,
  type Install,
  installOf,
  installs,
  settingsVersions,
  startInstall,
} from "@/lib/installs"
import { buttonOf } from "@/model/component-button"
import { type ComponentEntry, notHere, securityComponents } from "@/model/component-list"
import {
  conflictsOf,
  isChanged,
  isMissing,
  isUpgrade,
  needsDecision,
  type Next,
  nextOf,
  takeOverOf,
  touchesOthers,
  upgradesOf,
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
        <CatalogCopy />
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

/** The first plan, before the person gives any value. */
function useFirstPlan(id: string, installed: ComponentEntry["installed"], manageable: boolean) {
  const { data, error, isLoading } = useQuery({
    ...componentPlanQuery(id, { action: "install", takeOver: [] }),
    enabled: manageable,
  })
  // Someone installed it without Zeabur, and Zeabur refuses to change it.
  const foreign = installed?.installation?.source === "other" && isStatus(error, 409)
  return { data, foreign, loading: isLoading, error: foreign || data ? null : error }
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
  if (install?.plan?.done && edited?.base !== install.plan)
    setEdited({ values: {}, base: install.plan })
  const base = edited?.base ?? plan
  const setDraft = (values: Values, from = base) => {
    if (from) setEdited({ values, base: from })
  }
  const value = useSuggestion(id, focus, edited === undefined)
  const draft = edited?.values ?? suggestedDraft(base, id, focus, value)
  return { base, draft, setDraft }
}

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

/** The plan to show, the values the person gives, and what applies them. The plan is the one this
 * tab last applied, else the last one checked, else the first one read. */
function useInstall({ component, installed }: ComponentEntry, manageable: boolean) {
  const { id, displayName: name } = component
  const { job, install, focus } = useJob(id)
  // The last plan checked, and what the person let Zeabur take over in it.
  const [checked, setChecked] = useState<{ plan: Plan; takeOver: Schemas.TakeOver[] }>()
  const first = useFirstPlan(id, installed, manageable)
  const plan = install?.plan ?? checked?.plan ?? first.data
  const { base, draft, setDraft } = useDraft(id, focus, install, plan)
  const check = useMutation({
    mutationFn: ({
      base,
      values,
      takeOver,
    }: Pick<Install, "values" | "takeOver"> & { base: Plan; reviewOnly?: boolean }) =>
      planComponent(id, {
        action: "install",
        values,
        takeOver,
        settingsVersions: settingsVersions(base),
      }),
    onSuccess: (next, request) => {
      setChecked({ plan: next, takeOver: request.takeOver })
      if (!request.reviewOnly && !needsDecision(next, plan))
        startInstall({ id, name, action: "install", ...request }, next)
    },
  })
  /** Plans with the values as they are, and starts when the plan asks for nothing new. */
  const submit = (seen: Plan) => {
    const taken = install?.takeOver ?? checked?.takeOver ?? []
    setDraft(draft)
    setChecked({ plan: seen, takeOver: taken })
    dismissInstall(id)
    check.mutate({
      base: base ?? seen,
      values: draft,
      takeOver: [...taken, ...takeOverOf(conflictsOf(seen))],
    })
  }
  const review = (current: Plan, values: Values) => {
    dismissInstall(id)
    setDraft(values, current)
    setChecked({ plan: current, takeOver: [] })
    check.mutate({ base: current, values, takeOver: [], reviewOnly: true })
  }
  const error = [job?.error, check.error, first.error].find(Boolean)
  return {
    job,
    plan,
    changed: useChanged(id, changedBase(base, error), job),
    review,
    next: plan && nextOf(plan, installed, attemptOf(plan, draft, install)),
    focus,
    foreign: first.foreign,
    draft,
    setDraft,
    submit,
    loading: first.loading,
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
  return base && { base, current, saved: Boolean(job?.wrote) }
}

/** What this tab last installed or removed, and its install if that was the last. */
function useJob(id: string) {
  const search = useSearch({ from: "/cluster/components", shouldThrow: false })
  const focus = search?.component === id ? search.input : undefined
  const job = installOf(installs.useValue(), id)
  const [finished] = useState(() =>
    focus && job?.plan?.done && !job.running && !job.error ? job : undefined,
  )
  return { job, focus, install: job !== finished && job?.action === "install" ? job : undefined }
}

/** How the values compare with what the cluster holds, and how the last install went. */
const attemptOf = (plan: Plan, draft: Values, install: Install | undefined) => ({
  changed: isChanged(plan, draft),
  stopped: Boolean(install?.error),
})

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
  const { component, installed } = entry
  const manageable = !notHere(entry) && buttonOf(installed?.installation) !== undefined
  const install = useInstall(entry, manageable)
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
          manageable && !install.foreign ? (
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
  const plan = install.job?.running ? undefined : install.plan
  const installation = entry.installed?.installation
  const warnings = warningsOf(plan, installation !== undefined)
  return (
    <>
      <Standing entry={entry} install={install} />
      <Purpose component={component} />
      {installation ? <InPlace installation={installation} foreign={install.foreign} /> : null}
      <Warnings warnings={warnings} component={component} nameOf={nameOf} />
      <Settings install={install} />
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
  entry: { installed },
  install: { job, plan, error, changed, draft },
}: {
  entry: ComponentEntry
  install: Installing
}) {
  if (changed) return <ChangedSettings {...changed} draft={draft} />
  return (
    <>
      <Refusals plan={plan} error={error} />
      <Progress job={job} checked={plan} />
      {installed?.word === "down" ? <Down workload={installed.down} /> : null}
      {plan && !job?.running ? (
        <Conflicts writes={conflictsOf(plan)} optional={Boolean(installed?.installation)} />
      ) : null}
    </>
  )
}

/** What keeps the plan from running: the steps an update needs first, else the error. */
function Refusals({ plan, error }: Pick<Installing, "plan" | "error">) {
  const problem = error && toProblem(error)
  return (
    <>
      {upgradesOf(plan, problem).map((summary) => (
        <UpgradeWarning key={summary.key} summary={summary} />
      ))}
      {problem && !isUpgrade(problem) ? <Problem error={error} /> : null}
    </>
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
  if (job?.running) return null
  const refused = tried && isMissing(plan)
  return (
    <>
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
 * left. `checked`: the plan that says how an earlier install stopped. */
function Progress({ job, checked }: { job: Install | undefined; checked: Plan | undefined }) {
  const t = useT()
  const plan = job ? job.plan : checked
  if (!plan) return null
  if (job?.running) return <ComponentSteps plan={plan} />
  if (!plan.done) return <Failures plan={plan} />
  if (plan.action === "install") return null
  return (
    <>
      <p className="type-body text-main" role="status">
        {t("components.removed")}
      </p>
      <Leftovers items={plan.leftovers} />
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

const labels: Record<Exclude<Next, "update">, Parameters<ReturnType<typeof useT>>[0]> = {
  install: "settings.installCommand",
  reinstall: "components.reinstall",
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
  if (job?.running) return <Running action={job.action} />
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

function Running({ action }: { action: Install["action"] }) {
  const t = useT()
  return (
    <p className="mr-auto flex items-center gap-2 type-body text-secondary" role="status">
      <StatusDot health="progress" />
      {t(action === "install" ? "components.installingHere" : "components.removingHere")}
    </p>
  )
}

function NextStep({ entry, install: { plan, next, submit, checking } }: FooterProps) {
  const t = useT()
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
  const written = plan?.steps.some((s) => s.state !== "pending")
  if (entry.installed?.installation || written)
    return (
      <Button variant="secondary-destructive" size="sm" className="mr-auto" onClick={onRemove}>
        {t("settings.removeCommand")}
      </Button>
    )
  return calm ? <p className="mr-auto type-meta text-secondary">{t("components.calm")}</p> : null
}
