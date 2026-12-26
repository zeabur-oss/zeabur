import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import type { ComponentProps, ReactNode } from "react"
import { toast } from "sonner"
import FileTextIcon from "~icons/ph/file-text"
import TerminalWindowIcon from "~icons/ph/terminal-window"

import type { Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { evidenceQuery, projectProblemsQuery, queryClient } from "@/api/queries"
import { CopyText } from "@/components/copy-text"
import { useOpenTerminal } from "@/components/open-terminal"
import { fixLead, originSentence } from "@/components/origin"
import { LineButton } from "@/components/overview-card"
import { usePlanner } from "@/components/plan/planner"
import { Layers, Raw, type RawRow } from "@/components/problem"
import { RouteChecks } from "@/components/route-trace"
import { StatusDot } from "@/components/status"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"
import { useSentence, useT, writeSentence, type Sentence, type Translate } from "@/i18n"
import type { Copy } from "@/lib/copy"
import { serviceLink, yamlLink } from "@/lib/place"
import { writeBundle } from "@/model/bundle"
import { originOf } from "@/model/origin"
import { isTask, type Service } from "@/model/service"
import { nextStep, PortFixButton, quiet, type ButtonLook } from "@/components/wrong-port"
import type { ServicePlace } from "@/routes/search"

export type Diagnosis = Schemas.Diagnosis

/** The cluster problem behind a symptom, which fixing the service itself does not cure. */
function ClusterCause({ project, id }: { project: string; id: string }) {
  const t = useT()
  const write = useSentence()
  const problems = useQuery(projectProblemsQuery(project))
  const problem = problems.data?.items.find((p) => p.id === id)
  if (!problem) return null
  return (
    <p className="type-meta text-muted-foreground">
      {t("problems.causedBy")}
      {t("common.colon")}
      <Link to="/" className="text-foreground hover:underline">
        {write(problem.diagnosis.cause)}
      </Link>
    </p>
  )
}

export interface DiagnosisAction {
  tab: ServicePlace
  label:
    | "diagnosis.action.logs"
    | "diagnosis.action.memory"
    | "diagnosis.action.healthChecks"
    | "diagnosis.action.networking"
    | "diagnosis.action.networkingTab"
    | "diagnosis.action.events"
    | "diagnosis.action.replicas"
    | "diagnosis.action.reservation"
    | "diagnosis.action.variables"
    | "diagnosis.action.storage"
    | "diagnosis.action.yaml"
    | "diagnosis.action.security"
    | "overview.seeBuild"
  pod?: string
  /** The domain it is about, whose page opens. */
  domain?: string
  /** The object to edit, when it is not the service's workload. */
  object?: Schemas.ObjectReference
}

/** Where `action` on `service` is done. */
export const actionLink = (
  project: string,
  service: { kind: string; name: string },
  action: DiagnosisAction,
) => (action.object && yamlLink(project, action.object)) ?? serviceLink(project, service, action)

/** The step that fixes `d`; without `logs`, the events instead of the logs. */
export function diagnosisAction(d: Diagnosis, logs = true): DiagnosisAction {
  const action = actionOf(d)
  return action.tab === "logs" && !logs
    ? { tab: "events", label: "diagnosis.action.events", pod: action.pod }
    : action
}

/** Where each remedy of a service is done: its tab, and the button that opens it. */
const remedyAction: Record<
  Exclude<Schemas.Remedy, "seeComponents" | "seeNodes">,
  Omit<DiagnosisAction, "pod">
> = {
  readLogs: { tab: "logs", label: "diagnosis.action.logs" },
  readEvents: { tab: "events", label: "diagnosis.action.events" },
  readBuild: { tab: "deployments", label: "overview.seeBuild" },
  setMemory: { tab: "compute", label: "diagnosis.action.memory" },
  setRequests: { tab: "compute", label: "diagnosis.action.reservation" },
  setReplicas: { tab: "compute", label: "diagnosis.action.replicas" },
  setHealthChecks: { tab: "health-checks", label: "diagnosis.action.healthChecks" },
  setNetworking: { tab: "networking", label: "diagnosis.action.networking" },
  setVariables: { tab: "variables", label: "diagnosis.action.variables" },
  setStorage: { tab: "storage", label: "diagnosis.action.storage" },
  setSecurity: { tab: "security", label: "diagnosis.action.security" },
  editObject: { tab: "yaml", label: "diagnosis.action.yaml" },
}

const firstPod = (d: Diagnosis) => ({ pod: d.pods[0] })

/** What the action of `d` opens on its tab. */
const opens: Partial<Record<DiagnosisAction["tab"], (d: Diagnosis) => Partial<DiagnosisAction>>> = {
  logs: firstPod,
  events: firstPod,
  networking: ({ cause }) => {
    // The Kubernetes Service to create has no domain and no YAML yet.
    if (cause.key === "diagnosis.unreachable.cause.noGoverning")
      return { label: "diagnosis.action.networkingTab" }
    const address = cause.params?.address
    return typeof address === "string" ? { domain: address } : {}
  },
  yaml: (d) =>
    d.kind === "unreachable" ? { object: d.evidence.find((e) => e.kind === "Service") } : {},
}

function actionOf(d: Diagnosis): DiagnosisAction {
  // A service's own diagnosis is never done on the cluster's pages.
  const remedy = d.remedy === "seeComponents" || d.remedy === "seeNodes" ? "readEvents" : d.remedy
  const action = remedyAction[remedy]
  return { ...action, ...opens[action.tab]?.(d) }
}

function rawRows(t: Translate, d: Diagnosis, service?: Service): RawRow[] {
  const pod = service?.pods.find((p) => p.name === d.pods[0])
  const container = pod?.containerStatuses?.find((c) => c.name === d.container)
  // Other service-wide kinds (traffic, quota, scheduling) show their evidence, not this reason.
  const whole = d.kind === "unexplained" ? service?.status.reason : undefined
  return [
    ...rawRow(t("diagnosis.replica"), pod?.name),
    ...rawRow(t("problem.reason"), reasonOf(container) ?? pod?.reason ?? whole),
    ...(container ? stopRows(t, container) : []),
  ]
}

const lastStop = (c: Schemas.ContainerStatusSummary) => c.lastTermination ?? c.terminated

const reasonOf = (c?: Schemas.ContainerStatusSummary) =>
  c && (c.waiting?.reason ?? lastStop(c)?.reason)

function stopRows(t: Translate, container: Schemas.ContainerStatusSummary): RawRow[] {
  const ended = lastStop(container)
  return [
    ...rawRow(t("diagnosis.exitCode"), ended?.exitCode),
    ...rawRow(t("metric.restarts"), container.restarts || undefined),
    ...rawRow(t("problem.message"), ended?.message),
  ]
}

const rawRow = (label: string, value?: string | number | null): RawRow[] =>
  value == null || value === "" ? [] : [[label, String(value)]]

/** The diagnosis as plain text, for a ticket or a chat with whoever can fix it. */
function diagnosisText(
  t: Translate,
  write: (s: Sentence) => string,
  d: Diagnosis,
  service: Service,
  project: string,
): string {
  const { origin, fixer } = originOf(d)
  return [
    `${project}/${service.kind}/${service.name}`,
    write(d.cause),
    ...[originSentence(t, origin)].filter((s) => s !== undefined),
    write(d.why),
    `${fixLead(t, fixer) ?? `${t("problem.whatToDo")}${t("common.colon")}`}${write(d.fix)}`,
    ...rawRows(t, d, service).map(([label, value]) => `${label}: ${value}`),
    ...d.evidence.map((e) => `${t("diagnosis.evidence")}: ${e.kind} ${e.name}`),
    ...(d.lastSeenAt ? [`${t("diagnosis.lastSeen")}: ${d.lastSeenAt}`] : []),
  ].join("\n")
}

/** The whole diagnosis of `service`, its logs included. Between the copy and the paste is when the
 * person can still act on what it holds, so the page says it then. */
export async function diagnosisCopy(
  t: Translate,
  project: string,
  service: Pick<Service, "kind" | "name">,
): Promise<Copy> {
  const bundle = await queryClient.query(evidenceQuery(project, service.kind, service.name))
  return {
    text: writeBundle(bundle.markdown, (sentence) => writeSentence(t, sentence)),
    onCopied: () => toast.success(t("diagnosis.copied"), { duration: 10_000 }),
  }
}

export const diagnosisKey = (d: Diagnosis) =>
  [d.kind, d.container, d.cause.key, d.cause.params?.address].join("/")

interface AboutDiagnosis {
  d: Diagnosis
  service: Service
  project: string
  /** What the cause also takes down. */
  also?: ReactNode
  /** The address it is about. */
  route?: Schemas.RouteTraceView
  /** The tab this is shown on, which needs no link to itself. */
  here?: "networking"
  /** What to do, where more is known than the diagnosis says. */
  fix?: string
}

/** A diagnosis on its own: everything the page leaves out beside its cause. */
export function DiagnosisDrawer({
  onClose,
  known,
  ...about
}: AboutDiagnosis & {
  onClose: () => void
  /** What is known where the cause is not: it comes first, and the cause is no title then. */
  known?: ReactNode
}) {
  const t = useT()
  const write = useSentence()
  return (
    <Drawer
      open
      onOpenChange={(open) => (open ? undefined : onClose())}
      size="md"
      title={known ? t("failure.title") : write(about.d.cause)}
      closeLabel={t("common.close")}
    >
      {known ? <div className="mb-6 flex flex-col gap-5">{known}</div> : null}
      <div className="flex flex-col gap-1.5 type-body">
        {known ? <p className="font-medium text-main">{write(about.d.cause)}</p> : null}
        <DiagnosisBody {...about} />
      </div>
    </Drawer>
  )
}

/** Everything under a diagnosis's cause: why, what to do, and what it was read from. */
function DiagnosisBody({ d, service, project, also, route, here, fix }: AboutDiagnosis) {
  const t = useT()
  const write = useSentence()
  const raw = rawRows(t, d, service)
  const { origin, fixer } = originOf(d)
  const lead = fixLead(t, fixer)
  const where = lead ? undefined : originSentence(t, origin)
  const copy = (
    <CopyDiagnosis d={d} service={service} project={project} primary={lead !== undefined} />
  )
  return (
    <>
      {where ? <p className="text-secondary">{where}</p> : null}
      {d.causedBy ? <ClusterCause project={project} id={d.causedBy} /> : null}
      <Layers
        why={write(d.why)}
        also={also}
        fix={fix ?? write(d.fix)}
        fixLead={lead}
        action={
          <DiagnosisActions
            d={d}
            service={service}
            project={project}
            route={route}
            here={here}
            copy={copy}
            copyFirst={lead !== undefined}
          />
        }
        evidence={d.evidence}
        lastSeen={d.lastSeenAt}
      >
        {raw.length > 0 ? <Raw rows={raw} /> : null}
      </Layers>
      {route ? <RouteChecks route={route} /> : null}
    </>
  )
}

function DiagnosisActions({
  d,
  service,
  project,
  route,
  here,
  copy,
  copyFirst,
}: {
  d: Diagnosis
  service: Service
  project: string
  route?: Schemas.RouteTraceView
  here?: string
  copy: ReactNode
  copyFirst: boolean
}) {
  const t = useT()
  const logs = useLogsReadable(project)
  const action = diagnosisAction(d, logs)
  const pod = action.pod ?? d.pods[0]
  return (
    <span className="flex flex-wrap items-center gap-1.5">
      {copyFirst ? copy : null}
      <PlannedFix d={d} project={project} service={service} route={route} />
      {action.tab === here ? null : (
        <Link {...actionLink(project, service, action)} className={buttonVariants(quiet)}>
          {action.tab === "logs" ? (
            <FileTextIcon aria-hidden="true" data-icon="inline-start" />
          ) : null}
          {t(action.label)}
        </Link>
      )}
      {aboutReplicas(d) ? (
        <LogsAndTerminal
          project={project}
          service={service}
          pod={pod}
          logs={logs && action.tab !== "logs"}
        />
      ) : null}
      {copyFirst ? null : copy}
    </span>
  )
}

/** Whether the replicas' logs can say more; they know nothing of a build or of the way to them. */
export const aboutReplicas = (d: Diagnosis) =>
  d.kind !== "unreachable" && d.remedy !== "setNetworking" && d.remedy !== "readBuild"

function CopyDiagnosis({
  d,
  service,
  project,
  ...look
}: { d: Diagnosis; service: Service; project: string } & Pick<
  ComponentProps<typeof CopyText>,
  "primary" | "size"
>) {
  const t = useT()
  const write = useSentence()
  return (
    <CopyText
      {...look}
      value={async () => {
        try {
          return await diagnosisCopy(t, project, service)
        } catch {
          return diagnosisText(t, write, d, service, project)
        }
      }}
      label={t("diagnosis.copy")}
    />
  )
}

/** The one step that removes `d`, as the page's main button: the change the server worked out, what
 * to hand to the person who must act, or the tab where it is done. */
export function NextFix({
  d,
  project,
  service,
  route,
  toLogs = null,
}: {
  d: Diagnosis
  project: string
  service: Service
  route?: Schemas.RouteTraceView
  /** The button that leads to the logs, for when they are where to go. */
  toLogs?: ReactNode
}) {
  const t = useT()
  const logs = useLogsReadable(project)
  if (d.portFix != null || route?.fix != null)
    return <PlannedFix d={d} project={project} service={service} route={route} look={nextStep} />
  if (fixLead(t, originOf(d).fixer))
    return <CopyDiagnosis d={d} service={service} project={project} primary size="default" />
  const action = diagnosisAction(d, logs)
  if (action.tab === "logs") return toLogs
  return (
    <Link {...actionLink(project, service, action)} className={buttonVariants(nextStep)}>
      {t(action.label)}
    </Link>
  )
}

/** The change the server already worked out, one click from its review. */
function PlannedFix({
  d,
  project,
  service,
  route,
  look = quiet,
}: {
  d: Diagnosis
  project: string
  service: Service
  route?: Schemas.RouteTraceView
  look?: ButtonLook
}) {
  if (d.portFix)
    return <PortFixButton project={project} service={service} fix={d.portFix} look={look} />
  if (!route?.fix) return null
  return (
    <RouteFixButton project={project} service={service} route={route} fix={route.fix} look={look} />
  )
}

function RouteFixButton({
  project,
  service,
  route,
  fix,
  look,
}: {
  project: string
  service: Service
  route: Schemas.RouteTraceView
  fix: NonNullable<Schemas.RouteTraceView["fix"]>
  look: ButtonLook
}) {
  const t = useT()
  const planner = usePlanner(project)
  return (
    <>
      <Button
        {...look}
        onClick={() =>
          void planner.plan({
            title: t("trace.fixTitle", route.address),
            changes: fix.changes,
            service: { kind: service.kind, name: service.name },
          })
        }
      >
        {t("trace.fix")}
      </Button>
      {planner.dialog}
    </>
  )
}

function LogsAndTerminal({
  project,
  service,
  pod,
  logs,
}: {
  project: string
  service: Service
  pod?: string
  logs: boolean
}) {
  const t = useT()
  const open = useOpenTerminal()
  const runs = !isTask(service.kind) && service.pods.some((p) => p.ready)
  return (
    <>
      {logs ? (
        <Link
          {...serviceLink(project, service, { tab: "logs", pod })}
          className={buttonVariants({ variant: "ghost", size: "sm" })}
        >
          <FileTextIcon aria-hidden="true" data-icon="inline-start" />
          {t("tab.logs")}
        </Link>
      ) : null}
      {runs ? (
        <Button variant="ghost" size="sm" onClick={() => open.service(project, service, pod)}>
          <TerminalWindowIcon aria-hidden="true" data-icon="inline-start" />
          {t("tab.terminal")}
        </Button>
      ) : null}
    </>
  )
}

/** One more thing that is wrong, below a card's main state; it opens what the server says. */
export function DiagnosisLine({
  diagnosis,
  onOpen,
}: {
  diagnosis: Schemas.Diagnosis
  onOpen: (d: Schemas.Diagnosis) => void
}) {
  const write = useSentence()
  return (
    <LineButton onClick={() => onOpen(diagnosis)}>
      <StatusDot health={diagnosis.severity} />
      <span className="min-w-0 font-medium break-words">{write(diagnosis.cause)}</span>
    </LineButton>
  )
}
