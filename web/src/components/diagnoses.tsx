import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import FileTextIcon from "~icons/ph/file-text"
import TerminalWindowIcon from "~icons/ph/terminal-window"

import type { Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { evidenceQuery, projectIncidentsQuery, queryClient } from "@/api/queries"
import { CopyText } from "@/components/copy-text"
import { fixLead, originSentence } from "@/components/origin"
import { Layers, Raw, type RawRow } from "@/components/problem"
import { Entry, Section } from "@/components/section"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { useSentence, useT, writeSentence, type Sentence, type Translate } from "@/i18n"
import { openShell } from "@/lib/dock"
import { serviceLink } from "@/lib/place"
import { writeBundle } from "@/model/bundle"
import { originOf } from "@/model/origin"
import { isTask, statusOf, type Service } from "@/model/service"
import { troubleTone } from "@/model/severity"
import type { WrongPort } from "@/model/wrong-port"
import { PortOfferButton, wrongPortWords } from "@/components/wrong-port"
import type { ServicePlace } from "@/routes/search"

export type Diagnosis = Schemas.Diagnosis

/** The cluster problem behind a symptom, which fixing the service itself does not cure. */
function IncidentCause({ project, id }: { project: string; id: string }) {
  const t = useT()
  const write = useSentence()
  const incidents = useQuery(projectIncidentsQuery(project))
  const incident = incidents.data?.items.find((i) => i.id === id)
  if (!incident) return null
  return (
    <p className="type-meta text-muted-foreground">
      {t("incident.causedBy")}
      {t("common.colon")}
      <Link to="/" className="text-foreground hover:underline">
        {write(incident.cause)}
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
    | "diagnosis.action.events"
    | "diagnosis.action.replicas"
    | "diagnosis.action.reservation"
    | "diagnosis.action.variables"
    | "diagnosis.action.storage"
    | "diagnosis.action.yaml"
    | "diagnosis.action.security"
  pod?: string
}

/** The step that fixes `d`, or its logs with `toLogs`; without `logs`, the events instead of the
 * logs. */
export function diagnosisAction(d: Diagnosis, logs = true, toLogs = false): DiagnosisAction {
  const action: DiagnosisAction = toLogs
    ? { tab: "logs", label: "diagnosis.action.logs", pod: d.pods[0] }
    : actionOf(d)
  return action.tab === "logs" && !logs
    ? { tab: "events", label: "diagnosis.action.events", pod: action.pod }
    : action
}

/** Where each remedy is done: its tab, and the button that opens it. */
const remedyAction: Record<Schemas.Remedy, Omit<DiagnosisAction, "pod">> = {
  readLogs: { tab: "logs", label: "diagnosis.action.logs" },
  readEvents: { tab: "events", label: "diagnosis.action.events" },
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

function actionOf(d: Diagnosis): DiagnosisAction {
  const action = remedyAction[d.remedy]
  return action.tab === "logs" || action.tab === "events" ? { ...action, pod: d.pods[0] } : action
}

export function DiagnosisLine({ diagnoses }: { diagnoses?: Diagnosis[] }) {
  const write = useSentence()
  const first = diagnoses?.[0]
  if (!first) return null
  return <span className="type-meta text-foreground">{write(first.cause)}</span>
}

function rawRows(t: Translate, d: Diagnosis, service?: Service): RawRow[] {
  const pod = service?.pods.find((p) => p.name === d.pods[0])
  const container = pod?.containerStatuses?.find((c) => c.name === d.container)
  const ended = container?.lastTermination ?? container?.terminated ?? undefined
  // Other service-wide kinds (traffic, quota, scheduling) show their evidence, not this reason.
  const reason =
    container?.waiting?.reason ??
    ended?.reason ??
    pod?.reason ??
    (d.kind === "unexplained" ? service?.status.reason : undefined)
  return [
    ...(pod ? [[t("diagnosis.replica"), pod.name] as const] : []),
    ...(reason ? [[t("problem.reason"), reason] as const] : []),
    ...(ended ? [[t("diagnosis.exitCode"), String(ended.exitCode)] as const] : []),
    ...(container && container.restarts > 0
      ? [[t("metric.restarts"), String(container.restarts)] as const]
      : []),
    ...(ended?.message ? [[t("problem.message"), ended.message] as const] : []),
  ]
}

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

/** The diagnoses of a service on a page about something else, such as its database. */
export function Diagnoses({
  diagnoses,
  service,
  project,
}: {
  diagnoses?: Diagnosis[]
  service: Service
  project: string
}) {
  const t = useT()
  if (!diagnoses || diagnoses.length === 0) return null
  return (
    <Section id="attention" title={t("attention.title")} count={diagnoses.length}>
      {diagnoses.map((d) => (
        <DiagnosisEntry key={diagnosisKey(d)} d={d} service={service} project={project} />
      ))}
    </Section>
  )
}

export const diagnosisKey = (d: Diagnosis) => `${d.kind}/${d.container ?? ""}/${d.cause.key}`

export function DiagnosisEntry({
  d,
  service,
  project,
  also,
  wrongPort,
}: {
  d: Diagnosis
  service: Service
  project: string
  /** What the cause also takes down. */
  also?: ReactNode
  /** The app doesn't listen on its port: said in place of its failing traffic check. */
  wrongPort?: WrongPort
}) {
  const t = useT()
  const write = useSentence()
  const words = wrongPort
    ? wrongPortWords(t, wrongPort)
    : { cause: write(d.cause), why: write(d.why), fix: write(d.fix) }
  const raw = rawRows(t, d, service)
  const { origin, fixer } = originOf(d)
  const lead = fixLead(t, fixer)
  const where = lead ? undefined : originSentence(t, origin)
  const copy = (
    <CopyText
      primary={lead !== undefined}
      value={async () => {
        try {
          const bundle = await queryClient.query(evidenceQuery(project, service.kind, service.name))
          return writeBundle(bundle.markdown, (sentence) => writeSentence(t, sentence))
        } catch {
          return diagnosisText(t, write, d, service, project)
        }
      }}
      label={t("diagnosis.copy")}
    />
  )
  return (
    <Entry health={troubleTone(statusOf(service).health)} title={words.cause}>
      {where ? <p className="text-secondary">{where}</p> : null}
      {d.incident ? <IncidentCause project={project} id={d.incident} /> : null}
      <Layers
        why={words.why}
        also={also}
        fix={words.fix}
        fixLead={lead}
        action={
          <DiagnosisActions
            d={d}
            service={service}
            project={project}
            wrongPort={wrongPort}
            copy={copy}
            copyFirst={lead !== undefined}
          />
        }
        evidence={d.evidence}
        lastSeen={d.lastSeenAt}
      >
        {raw.length > 0 ? <Raw rows={raw} /> : null}
      </Layers>
    </Entry>
  )
}

function DiagnosisActions({
  d,
  service,
  project,
  wrongPort,
  copy,
  copyFirst,
}: {
  d: Diagnosis
  service: Service
  project: string
  wrongPort?: WrongPort
  copy: ReactNode
  copyFirst: boolean
}) {
  const t = useT()
  const logs = useLogsReadable(project)
  const button = buttonVariants({ variant: "outline", size: "sm" })
  const action = diagnosisAction(d, logs, wrongPort !== undefined)
  const pod = action.pod ?? d.pods[0]
  return (
    <span className="flex flex-wrap items-center gap-1.5">
      {copyFirst ? copy : null}
      {wrongPort?.offer ? (
        <PortOfferButton project={project} service={service} offer={wrongPort.offer} />
      ) : null}
      <Link
        {...serviceLink(project, service, { tab: action.tab, pod: action.pod })}
        className={button}
      >
        {wrongPort ? <FileTextIcon aria-hidden="true" data-icon="inline-start" /> : null}
        {t(action.label)}
      </Link>
      <LogsAndTerminal
        project={project}
        service={service}
        pod={pod}
        logs={logs && action.tab !== "logs"}
      />
      {copyFirst ? null : copy}
    </span>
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
        <Button variant="ghost" size="sm" onClick={() => openShell(project, service, pod)}>
          <TerminalWindowIcon aria-hidden="true" data-icon="inline-start" />
          {t("tab.terminal")}
        </Button>
      ) : null}
    </>
  )
}
