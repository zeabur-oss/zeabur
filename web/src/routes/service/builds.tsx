import { useMutation, useQuery } from "@tanstack/react-query"
import { Link, useParams, useSearch } from "@tanstack/react-router"
import { useState } from "react"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import CubeIcon from "~icons/ph/cube"
import FolderSimpleIcon from "~icons/ph/folder-simple"
import GitBranchIcon from "~icons/ph/git-branch"
import RocketLaunchIcon from "~icons/ph/rocket-launch"
import UploadSimpleIcon from "~icons/ph/upload-simple"

import { toProblem } from "@/api/client"
import { cn } from "@/lib/utils"
import * as zeabur from "@/api/zeabur"
import { buildStepsQuery, buildsQuery, capabilitiesQuery, logsQuery } from "@/api/queries"
import { useGitRepository } from "@/components/add/git-repository"
import { StepList } from "@/components/build-steps"
import { PrototypeSwitcher } from "@/components/prototype-switcher"
import {
  VariantA,
  VariantB,
  VariantC,
  VariantD,
  variants,
} from "@/routes/service/build-record-proto/variants"
import { Ago, CopyButton, Segmented } from "@/components/bits"
import { InstallAlert } from "@/components/install-alert"
import { LoadingRows } from "@/components/page"
import { GateTip, useHereGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { FormField } from "@/components/form-field"
import { Problem } from "@/components/problem"
import { UploadFolderDrawer, UploadProgress } from "@/components/upload-folder"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import { CopyInput } from "@zeabur-oss/design-system/components/copy-input"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { Empty, EmptyDescription, EmptyHeader } from "@zeabur-oss/design-system/components/empty"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import {
  SummaryCard,
  SummaryCardActions,
  SummaryCardFact,
  SummaryCardFacts,
  SummaryCardMain,
  SummaryCardSince,
  SummaryCardStatus,
  SummaryCardWord,
} from "@zeabur-oss/design-system/components/summary-card"
import { Switch } from "@zeabur-oss/design-system/components/switch"
import { Timeline, TimelineItem } from "@zeabur-oss/design-system/components/timeline"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import {
  branchOf,
  buildProblem,
  builtContainers,
  durationOf,
  foreignPolicy,
  takesNewBuilds,
  newBuildsUpdate,
  reasonKey,
  runsLatest,
  runFinished,
  runsOf,
  shortSha,
  type Build,
  type BuildRun,
  type Builds,
  type Built,
  notReadyMessage,
} from "@/model/builds"
import { missingKeel } from "@/model/git-service"
import { imageTag, isTask, type Service } from "@/model/service"

/** The service's builds, when a Zeabur Builder `Build` makes one of its images. */
export function useServiceBuilds(project: string, service: Service) {
  const builds = useQuery({
    ...buildsQuery(project),
    refetchInterval: (query) => (query.state.data?.building ? 5_000 : 30_000),
  })
  const built = builds.data ? builtContainers(service, builds.data.builds) : []
  return { builds, built }
}

export function BuildsTab({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const { builds, built } = useServiceBuilds(project, service)
  // The Builds tab is not part of the service draft, so its switch plans at once.
  const planner = usePlanner(project, undefined, true)
  if (builds.isPending) return <LoadingRows label={t("common.loading")} rows={4} />
  if (builds.isError) return <Problem error={builds.error} />
  if (built.length === 0)
    return (
      <Empty size="sm">
        <EmptyHeader>
          <EmptyDescription>{t("builds.notBuilt")}</EmptyDescription>
        </EmptyHeader>
      </Empty>
    )
  return (
    <div className="flex flex-col gap-8">
      {built.map((b) => (
        <BuildView
          key={`${b.container}/${b.build.name}`}
          project={project}
          service={service}
          built={b}
          data={builds.data}
          several={built.length > 1}
          plan={planner.plan}
        />
      ))}
      {planner.dialog}
    </div>
  )
}

type Plan = ReturnType<typeof usePlanner>["plan"]

function BuildView({
  project,
  service,
  built,
  data,
  several,
  plan,
}: {
  project: string
  service: Service
  built: Built
  data: Builds
  several: boolean
  plan: Plan
}) {
  const t = useT()
  const { build } = built
  const runs = runsOf(data.runs, build)
  const latest = runs[0]
  const managed = service.provenance.tool ?? undefined
  const deploy = () =>
    build.latestImage &&
    plan({
      title: t("title.deployBuild", service.name),
      changes: [
        {
          op: "image",
          workload: { kind: service.kind, name: service.name },
          container: several ? built.container : undefined,
          image: build.latestImage,
        },
      ],
    })
  const rebuild = () =>
    plan({ title: t("title.rebuild", build.name), changes: [{ op: "rebuild", build: build.name }] })
  return (
    <>
      <Summary
        project={project}
        service={service}
        built={built}
        latest={latest}
        several={several}
        managed={managed}
        onDeploy={deploy}
        onRebuild={rebuild}
      />
      {build.builder === "agent" ? (
        <>
          <AgentPlan build={build} runs={runs} />
          <FreshPlan build={build} plan={plan} />
        </>
      ) : null}
      {isTask(service.kind) ? null : (
        <AutoUpdate
          service={service}
          build={build}
          keelWebhook={data.keelWebhook}
          managed={managed}
          plan={plan}
        />
      )}
      <History project={project} runs={runs} build={build} />
    </>
  )
}

const words = {
  Pending: "builds.word.pending",
  Planning: "builds.word.planning",
  Building: "builds.word.building",
  Succeeded: "builds.word.succeeded",
  Failed: "builds.word.failed",
  Cancelled: "builds.word.cancelled",
} as const

/** Whether the service runs the newest image, in a sentence. */
function currentWords(
  t: ReturnType<typeof useT>,
  service: Service,
  build: Build,
  current: boolean | undefined,
) {
  if (current === true) return t("builds.current", service.name)
  if (current === false && build.latestImage)
    return t("builds.behind", service.name, imageTag(build.latestImage))
  return t("builds.noImage")
}

/** The word for where the build is: waiting for the folder, why it cannot build, or its run. */
function statusWord(
  t: ReturnType<typeof useT>,
  { waiting, problem, latest }: { waiting: boolean; problem: Build["problem"]; latest?: BuildRun },
) {
  if (waiting) return t("builds.word.waitingUpload")
  if (!problem) return phaseWord(t, latest)
  if (!problem.lasting) return t("builds.word.retrying")
  return t(
    problem.condition === "BuilderReady"
      ? "builds.word.builderMissing"
      : "builds.word.sourceFailed",
  )
}

function phaseWord(t: ReturnType<typeof useT>, run?: BuildRun) {
  const key = run?.phase ? words[run.phase as keyof typeof words] : undefined
  return key ? t(key) : t("builds.word.none")
}

/** Where the Git host takes a deploy key for the repository, when Zeabur knows. */
function DeployKeyPageLink({ url }: { url: string }) {
  const t = useT()
  const { repo } = useGitRepository(url)
  const page = repo?.deployKeyPage
  if (!repo || !page) return null
  return (
    <a
      href={page}
      target="_blank"
      rel="noreferrer"
      className="inline-flex items-center gap-1 self-start text-sm text-foreground hover:underline"
    >
      {t("add.deployKeyOpen", repo.host === "github.com" ? "GitHub" : "GitLab")}
      <ArrowSquareOutIcon aria-hidden="true" className="size-3.5" />
    </a>
  )
}

/** What to do when the Git host refuses the Build's credentials; for a deploy key, the key to add
 * again, read from its Secret only when asked. */
function Refused({
  project,
  build,
  kind,
}: {
  project: string
  build: Build
  kind: "deployKey" | "token"
}) {
  const t = useT()
  const show = useMutation({
    mutationFn: async () => await zeabur.revealDeployKey(project, build.name),
  })
  return (
    <div className="mt-1 flex max-w-prose flex-col gap-2">
      <p className="text-sm text-fail-strong">{t(`builds.rejected.${kind}`)}</p>
      {kind === "deployKey" ? (
        show.data ? (
          <FormField label={t("add.deployKeyPublic")}>
            <CopyInput value={show.data.publicKey} copyLabel={t("common.copy")} />
          </FormField>
        ) : (
          <Button
            variant="outline"
            size="sm"
            className="self-start"
            disabled={show.isPending}
            onClick={() => show.mutate()}
          >
            {t("builds.showKey")}
          </Button>
        )
      ) : null}
      {kind === "deployKey" ? <DeployKeyPageLink url={build.gitUrl ?? ""} /> : null}
      {show.isError ? (
        <Alert variant="destructive" role="alert">
          <AlertDescription>{toProblem(show.error).detail}</AlertDescription>
        </Alert>
      ) : null}
    </div>
  )
}

function Summary({
  project,
  service,
  built,
  latest,
  several,
  managed,
  onDeploy,
  onRebuild,
}: {
  project: string
  service: Service
  built: Built
  latest?: BuildRun
  several: boolean
  managed?: string
  onDeploy: () => void
  onRebuild: () => void
}) {
  const t = useT()
  const { locale } = useI18n()
  const { build, image } = built
  const current = runsLatest(image, build)
  const since = latest?.startedAt ?? latest?.createdAt
  const problem = buildProblem(build, latest)
  const branch = branchOf(build)
  const failedRun = !problem && latest?.phase === "Failed" ? latest : undefined
  const failure = problem?.message ?? (failedRun ? undefined : notReadyMessage(build))
  const refused = build.rejectedCredentials
  const waiting = build.awaitingUpload && !build.latestImage
  return (
    <SummaryCard aria-label={t("builds.status", build.name)}>
      <SummaryCardMain>
        <SummaryCardStatus tone={summaryTone(problem, latest)}>
          <SummaryCardWord>{statusWord(t, { waiting, problem, latest })}</SummaryCardWord>
        </SummaryCardStatus>
        {since ? (
          <SummaryCardSince>
            {t("builds.since", formatAgo(since, locale), shortSha(latest?.revision) ?? "")}
          </SummaryCardSince>
        ) : null}
        <p className="mt-1 max-w-prose text-sm text-secondary">
          {waiting
            ? t("builds.waitingUpload", service.name)
            : currentWords(t, service, build, current)}
        </p>
        <Failure problem={problem} failure={failure} failedRun={failedRun} refused={!!refused} />
        {refused ? <Refused project={project} build={build} kind={refused} /> : null}
        <UploadProgress project={project} build={build.name} />
        {build.suspended ? (
          <p className="mt-1 text-sm text-warn-strong">{t("builds.suspended")}</p>
        ) : null}
        <SummaryFacts built={built} branch={branch} several={several} />
        <SummaryActions
          project={project}
          build={build}
          current={current}
          managed={managed}
          waiting={!!waiting}
          onDeploy={onDeploy}
          onRebuild={onRebuild}
        />
      </SummaryCardMain>
    </SummaryCard>
  )
}

function SummaryActions({
  project,
  build,
  current,
  managed,
  waiting,
  onDeploy,
  onRebuild,
}: {
  project: string
  build: Build
  current: boolean | undefined
  managed?: string
  waiting: boolean
  onDeploy: () => void
  onRebuild: () => void
}) {
  const t = useT()
  const deployGate = useHereGate("changeServices")
  const rebuildGate = useHereGate("build")
  const deployButton = (
    <Button
      variant={current === false ? "default" : "outline"}
      size="sm"
      disabled={!build.latestImage || current === true || !!managed}
      onClick={onDeploy}
    >
      <RocketLaunchIcon aria-hidden="true" data-icon="inline-start" />
      {t("builds.deploy")}
    </Button>
  )
  return (
    <SummaryCardActions>
      {managed ? (
        <Tooltip content={t("builds.managedDeploy", managed)}>
          <span>{deployButton}</span>
        </Tooltip>
      ) : (
        <GateTip gate={deployGate}>{deployButton}</GateTip>
      )}
      {build.archive ? (
        <UploadAction project={project} build={build.name} primary={waiting} />
      ) : null}
      {waiting ? null : (
        <GateTip gate={rebuildGate}>
          <Button variant="outline" size="sm" onClick={onRebuild}>
            <ArrowClockwiseIcon aria-hidden="true" data-icon="inline-start" />
            {t("builds.rebuild")}
          </Button>
        </GateTip>
      )}
    </SummaryCardActions>
  )
}

function summaryTone(problem: ReturnType<typeof buildProblem>, latest?: BuildRun) {
  if (problem) return problem.lasting ? "fail" : "progress"
  return latest ? latest.health : "idle"
}

function Failure({
  problem,
  failure,
  failedRun,
  refused,
}: {
  problem: ReturnType<typeof buildProblem>
  failure?: string | null
  failedRun?: BuildRun
  refused: boolean
}) {
  if (failure) {
    const quiet = (problem && !problem.lasting) || refused
    return (
      <p
        className={cn(
          "mt-1 max-w-prose text-sm break-words",
          quiet ? "text-secondary" : "text-fail-strong",
        )}
        lang="en"
        translate="no"
      >
        {failure}
      </p>
    )
  }
  return failedRun ? <FailedRun run={failedRun} /> : null
}

function SummaryFacts({
  built,
  branch,
  several,
}: {
  built: Built
  branch: string | undefined
  several: boolean
}) {
  const t = useT()
  const { build } = built
  return (
    <SummaryCardFacts>
      <SourceFact build={build} branch={branch} />
      {build.latestImage ? (
        <SummaryCardFact label={t("builds.image")}>
          <CubeIcon aria-hidden="true" />
          <span className="truncate font-mono" title={build.latestImage} translate="no">
            {imageTag(build.latestImage)}
          </span>
          <CopyButton value={build.latestImage} />
        </SummaryCardFact>
      ) : null}
      {several ? (
        <SummaryCardFact label={t("builds.container")}>
          <span className="truncate font-mono" translate="no">
            {built.container}
          </span>
        </SummaryCardFact>
      ) : null}
      {build.builder ? (
        <SummaryCardFact label={t("builds.builder")}>
          <span className="truncate font-mono" translate="no">
            {build.builder}
          </span>
        </SummaryCardFact>
      ) : null}
    </SummaryCardFacts>
  )
}

/** The build ran out of memory: raise the project's build memory, in its settings. */
function OutOfMemory() {
  const t = useT()
  const { project } = useParams({ strict: false }) as { project: string }
  return (
    <p className="text-sm text-fail-strong">
      {t("builds.reason.OutOfMemory")}{" "}
      <Link
        to="/projects/$project/settings"
        params={{ project }}
        hash="builds"
        className="font-medium underline underline-offset-2"
      >
        {t("builds.oom.open")}
      </Link>
    </p>
  )
}

/** Why a run failed in a sentence, with the builder's own message behind Details. */
function FailedRun({ run }: { run: BuildRun }) {
  const t = useT()
  // The sentence for a build engine that did not start points at the message for the cause.
  const [open, setOpen] = useState(run.reason === "BuildkitdNotStarted")
  return (
    <div className="mt-1 flex max-w-prose flex-col items-start gap-1">
      {run.reason === "OutOfMemory" ? (
        <OutOfMemory />
      ) : (
        <p className="text-sm text-fail-strong">{t(reasonKey(run.reason))}</p>
      )}
      {run.message ? (
        <Collapsible open={open} onOpenChange={setOpen} className="w-full">
          <CollapsibleTrigger render={<Button variant="ghost" size="xs" className="-ml-2" />}>
            {t(open ? "builds.hideDetails" : "builds.details")}
          </CollapsibleTrigger>
          <CollapsibleContent>
            <pre
              className="mt-1 max-h-96 overflow-auto rounded-lg border border-main bg-muted p-3 font-mono text-xs leading-5 break-words whitespace-pre-wrap text-main"
              lang="en"
              translate="no"
            >
              {run.message}
            </pre>
          </CollapsibleContent>
        </Collapsible>
      ) : null}
    </div>
  )
}

/** The button that uploads a folder or archive to a build, with its drawer. */
export function UploadAction({
  project,
  build,
  primary,
}: {
  project: string
  build: string
  primary: boolean
}) {
  const t = useT()
  const gate = useHereGate("build")
  const [uploading, setUploading] = useState(false)
  return (
    <>
      <GateTip gate={gate}>
        <Button
          variant={primary ? "default" : "outline"}
          size="sm"
          onClick={() => setUploading(true)}
        >
          <UploadSimpleIcon aria-hidden="true" data-icon="inline-start" />
          {t("builds.upload")}
        </Button>
      </GateTip>
      {uploading ? (
        <UploadFolderDrawer project={project} build={build} onClose={() => setUploading(false)} />
      ) : null}
    </>
  )
}

/** Where the build takes its source from: the uploaded folder or the Git repository. */
function SourceFact({ build, branch }: { build: Build; branch: string | undefined }) {
  const t = useT()
  if (build.archive)
    return (
      <SummaryCardFact label={t("overview.source")}>
        <FolderSimpleIcon aria-hidden="true" />
        <span className="truncate">{t("builds.sourceUpload")}</span>
        {build.archiveDigest ? (
          <span className="truncate font-mono text-secondary" translate="no">
            {shortSha(build.archiveDigest)}
          </span>
        ) : null}
      </SummaryCardFact>
    )
  if (!build.gitUrl) return null
  return (
    <SummaryCardFact label={t("overview.source")}>
      <GitBranchIcon aria-hidden="true" />
      <span className="truncate font-mono" title={build.gitUrl} translate="no">
        {build.gitUrl.replace(/^https?:\/\//, "")}
        {branch ? `@${branch}` : ""}
      </span>
      {branch ? null : <span className="shrink-0 text-secondary">{t("builds.defaultBranch")}</span>}
    </SummaryCardFact>
  )
}

function AutoUpdate({
  service,
  build,
  keelWebhook,
  managed,
  plan,
}: {
  service: Service
  build: Build
  keelWebhook: string
  managed?: string
  plan: Plan
}) {
  const t = useT()
  const toggleGate = useHereGate("changeServices")
  const capabilities = useQuery({ ...capabilitiesQuery, retry: false })
  const missing = missingKeel(capabilities.data?.items)
  const on = takesNewBuilds(service)
  const policy = foreignPolicy(service)
  const toggle = (enabled: boolean) =>
    plan({
      title: t(enabled ? "title.autoUpdateOn" : "title.autoUpdateOff", service.name),
      changes: [
        {
          op: "autoUpdate",
          workload: { kind: service.kind, name: service.name },
          update: newBuildsUpdate(build, enabled, keelWebhook),
        },
      ],
    })
  const control = (
    <Switch
      checked={on}
      disabled={!!managed || (!!missing && !on)}
      onCheckedChange={toggle}
      aria-labelledby={`auto-update-${build.name}`}
    />
  )
  return (
    <section className="flex flex-col gap-3">
      <div className="flex items-start gap-3">
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <h2 id={`auto-update-${build.name}`} className="text-sm font-medium">
            {t("builds.autoUpdate")}
          </h2>
          <p className="text-sm text-secondary">
            {policy ? t("builds.autoUpdatePolicy", policy) : t("builds.autoUpdateHint")}
          </p>
        </div>
        {managed ? (
          <Tooltip content={t("builds.managedDeploy", managed)}>
            <span>{control}</span>
          </Tooltip>
        ) : (
          <GateTip gate={toggleGate}>{control}</GateTip>
        )}
      </div>
      {missing ? (
        missing.install ? (
          <InstallAlert
            variant="info"
            text={t("builds.keelMissing")}
            components={[missing.install]}
          />
        ) : (
          <Alert variant="info">
            <AlertDescription>{t("builds.keelUnavailable")}</AlertDescription>
          </Alert>
        )
      ) : null}
    </section>
  )
}

const dockerfileFrom = {
  agent: "builds.agent.from.agent",
  previous: "builds.agent.from.previous",
  repository: "builds.agent.from.repository",
} as const

type PlanReport = NonNullable<BuildRun["plan"]>

/** The facts of a plan that has them, as label and value. */
function planFacts(t: ReturnType<typeof useT>, locale: string, report: PlanReport) {
  const count = (n?: number) => (n ?? 0).toLocaleString(locale)
  const tokens = t("builds.agent.tokenCount", count(report.inputTokens), count(report.outputTokens))
  const facts: [string, string][] = [
    [t("builds.agent.language"), [report.language, report.version].filter(Boolean).join(" ")],
    [t("builds.agent.port"), report.port ? String(report.port) : ""],
    [t("builds.agent.buildVariables"), (report.buildVariables ?? []).join(", ")],
    [t("builds.agent.runtimeVariables"), (report.runtimeVariables ?? []).join(", ")],
    [t("builds.agent.tokens"), report.modelCalled ? tokens : ""],
  ]
  return facts.filter(([, value]) => value)
}

/** Why the plan stopped, or where its Dockerfile came from. */
function PlanOutcome({ report }: { report: PlanReport }) {
  const t = useT()
  const from = report.dockerfile
  if (report.stopped) {
    return (
      <div className="flex flex-col gap-1">
        <p className="text-sm font-medium">{t("builds.agent.stopped")}</p>
        <p className="max-w-prose text-sm break-words text-fail-strong" lang="en" translate="no">
          {report.detail ?? report.stopped}
        </p>
      </div>
    )
  }
  if (!from || !(from in dockerfileFrom)) return null
  return (
    <p className="text-sm text-secondary">
      {t(dockerfileFrom[from as keyof typeof dockerfileFrom])}
    </p>
  )
}

/** The switch that makes every build plan again. */
function FreshPlan({ build, plan }: { build: Build; plan: Plan }) {
  const t = useT()
  const gate = useHereGate("build")
  const toggle = (fresh: boolean) =>
    plan({
      title: t(fresh ? "title.freshPlanOn" : "title.freshPlanOff", build.name),
      changes: [{ op: "buildOptions", build: build.name, freshPlan: fresh }],
    })
  return (
    <section className="flex items-start gap-3">
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <h2 id={`fresh-${build.name}`} className="text-sm font-medium">
          {t("builds.agent.fresh")}
        </h2>
        <p className="text-sm text-secondary">{t("builds.agent.freshHint")}</p>
      </div>
      <GateTip gate={gate}>
        <Switch
          checked={!!build.freshPlan}
          onCheckedChange={toggle}
          aria-labelledby={`fresh-${build.name}`}
        />
      </GateTip>
    </section>
  )
}

/** What the agent's newest plan did: where the Dockerfile came from, what the model found and the
 * tokens it used. */
function AgentPlan({ build, runs }: { build: Build; runs: BuildRun[] }) {
  const t = useT()
  const { locale } = useI18n()
  const report = runs.find((r) => r.plan)?.plan
  const facts = report ? planFacts(t, locale, report) : []
  return (
    <section aria-labelledby={`agent-${build.name}`} className="flex flex-col gap-3">
      <SectionHeader id={`agent-${build.name}`} title={t("builds.agent.title")} />
      {report ? (
        <PlanOutcome report={report} />
      ) : (
        <p className="text-sm text-secondary">{t("builds.agent.none")}</p>
      )}
      {facts.length > 0 ? (
        <SummaryCardFacts className="mt-0">
          {facts.map(([label, value]) => (
            <SummaryCardFact key={label} label={label}>
              <span className="truncate font-mono" translate="no">
                {value}
              </span>
            </SummaryCardFact>
          ))}
        </SummaryCardFacts>
      ) : null}
    </section>
  )
}

const triggers = {
  webhook: "builds.trigger.webhook",
  poll: "builds.trigger.poll",
  manual: "builds.trigger.manual",
} as const

function History({ project, runs, build }: { project: string; runs: BuildRun[]; build: Build }) {
  const t = useT()
  const [now] = useState(() => Date.now())
  const { variant: picked } = useSearch({ strict: false }) as { variant?: string }
  const choices = [{ key: "0", name: "現在的設計" }, ...variants]
  const variant = choices.some((v) => v.key === picked) ? picked! : "A"
  if (runs.length === 0) return null
  return (
    <section aria-labelledby="builds-history" className="flex flex-col gap-4">
      <SectionHeader id="builds-history" title={t("builds.history")} />
      <Timeline aria-labelledby="builds-history">
        {runs.map((run, i) => {
          const ms = durationOf(run, now)
          const trigger = run.trigger ? triggers[run.trigger as keyof typeof triggers] : undefined
          return (
            <TimelineItem
              key={run.name}
              tone={run.health}
              time={<Ago iso={run.startedAt ?? run.createdAt} />}
              title={
                <span className="flex flex-wrap items-baseline gap-x-2">
                  {phaseWord(t, run)}
                  {run.revision ? (
                    <span className="font-mono text-xs font-normal text-secondary" translate="no">
                      {shortSha(run.revision)}
                    </span>
                  ) : null}
                </span>
              }
              meta={
                [
                  trigger ? t(trigger) : undefined,
                  ms === undefined ? undefined : t("builds.took", Math.round(ms / 1000)),
                  run.reason && run.phase === "Failed" ? run.reason : undefined,
                ]
                  .filter(Boolean)
                  .join(t("common.sep")) || undefined
              }
            >
              <RunRecord
                project={project}
                run={run}
                build={build}
                newest={i === 0}
                variant={variant}
              />
            </TimelineItem>
          )
        })}
      </Timeline>
      <PrototypeSwitcher variants={choices} current={variant} />
    </section>
  )
}

function RunRecord({
  project,
  run,
  build,
  newest,
  variant,
}: {
  project: string
  run: BuildRun
  build: Build
  newest: boolean
  variant: string
}) {
  const rawLog = run.pod ? (
    <RawLog project={project} pod={run.pod} containers={run.containers} />
  ) : runFinished(run) ? (
    <LogsGone message={undefined} />
  ) : null
  const props = { project, run, build, newest, rawLog }
  if (variant === "B") return <VariantB {...props} />
  if (variant === "C") return <VariantC {...props} />
  if (variant === "D") return <VariantD {...props} />
  if (variant === "A") return <VariantA {...props} />
  return <RunSteps project={project} run={run} newest={newest} />
}

/** A run's steps, open at first for the newest run while it builds or when it failed, with the raw
 * log one click away while the pod is there. */
function RunSteps({ project, run, newest }: { project: string; run: BuildRun; newest: boolean }) {
  const t = useT()
  const [open, setOpen] = useState(newest && (!runFinished(run) || run.phase === "Failed"))
  return (
    <Collapsible open={open} onOpenChange={setOpen}>
      <CollapsibleTrigger render={<Button variant="ghost" size="xs" className="-ml-2" />}>
        {t(open ? "builds.hideSteps" : "builds.steps")}
      </CollapsibleTrigger>
      <CollapsibleContent>
        {open ? <RunStepsBody project={project} run={run} /> : null}
      </CollapsibleContent>
    </Collapsible>
  )
}

function RunStepsBody({ project, run }: { project: string; run: BuildRun }) {
  const finished = runFinished(run)
  const steps = useQuery({
    ...buildStepsQuery(project, run.name, run.phase),
    refetchInterval: finished ? false : 3_000,
  })
  const stepError = steps.data?.steps.some((step) => step.message) ?? false
  return (
    <div className="mt-2 flex min-w-0 flex-col gap-2">
      {steps.isPending ? (
        <Skeleton variant="card" className="h-24 w-full" />
      ) : steps.isError ? (
        <Problem error={steps.error} />
      ) : (
        <StepList steps={steps.data} finished={finished} />
      )}
      {run.pod ? (
        <RawLog project={project} pod={run.pod} containers={run.containers} />
      ) : finished ? (
        <LogsGone message={stepError ? undefined : run.message} />
      ) : null}
    </div>
  )
}

function RawLog({
  project,
  pod,
  containers,
}: {
  project: string
  pod: string
  containers: string[]
}) {
  const t = useT()
  const [raw, setRaw] = useState(false)
  return (
    <>
      <Button variant="ghost" size="xs" className="-ml-2 self-start" onClick={() => setRaw(!raw)}>
        {t(raw ? "builds.hideRawLog" : "builds.rawLog")}
      </Button>
      {raw ? <PodLogs project={project} pod={pod} containers={containers} /> : null}
    </>
  )
}

/** A finished run whose pod is gone: its message, when no step shows the error, and that the
 * logs are gone. */
function LogsGone({ message }: { message: string | null | undefined }) {
  const t = useT()
  return (
    <>
      {message ? (
        <p
          className="font-mono text-xs break-words whitespace-pre-wrap text-secondary"
          lang="en"
          translate="no"
        >
          {message}
        </p>
      ) : null}
      <p className="text-sm text-secondary">{t("builds.logsGone")}</p>
    </>
  )
}

function PodLogs({
  project,
  pod,
  containers,
}: {
  project: string
  pod: string
  containers: string[]
}) {
  const t = useT()
  const [container, setContainer] = useState(
    containers.includes("build") ? "build" : (containers.at(-1) ?? ""),
  )
  const logs = useQuery(
    logsQuery(project, pod, { container, tailLines: 2000, previous: false, timestamps: false }),
  )
  return (
    <div className="mt-2 flex min-w-0 flex-col gap-2">
      {containers.length > 1 ? (
        <Segmented
          label={t("builds.step")}
          value={container}
          options={containers.map((c) => ({ value: c, label: c }))}
          onChange={setContainer}
        />
      ) : null}
      {logs.isPending ? (
        <Skeleton variant="card" className="h-40 w-full" />
      ) : logs.isError ? (
        toProblem(logs.error).unavailableLog ? (
          <p className="text-sm text-secondary">{t("builds.noLogsYet")}</p>
        ) : (
          <Problem error={logs.error} />
        )
      ) : (
        <pre
          className="max-h-96 overflow-auto rounded-lg border border-main bg-muted p-3 font-mono text-xs leading-5 text-main"
          translate="no"
        >
          {logs.data.lines.join("\n") || t("builds.emptyLog")}
        </pre>
      )}
    </div>
  )
}
