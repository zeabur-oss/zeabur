// Security, a view of Overview: what Falco saw the service do, and what Trivy Operator found in its
// images, with the first thing to do on top.
import { useQuery, type UseQueryResult } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import ArrowLeftIcon from "~icons/ph/arrow-left"
import ArrowUpRightIcon from "~icons/ph/arrow-up-right"
import ShieldCheckIcon from "~icons/ph/shield-check"

import { toProblem, type Schemas } from "@/api/client"
import { projectAlertsQuery, serviceVulnerabilitiesQuery } from "@/api/queries"
import { AlertDrawer, alertKey } from "@/components/alert-details"
import { Ago } from "@/components/bits"
import { EmptyPage } from "@/components/empty-page"
import { Behavior, FindingsLine } from "@/components/findings"
import {
  FactValue,
  LineButton,
  OverviewCard,
  OverviewFact,
  OverviewFacts,
  OverviewState,
} from "@/components/overview-card"
import { LoadingRows } from "@/components/page"
import { UnreadKinds } from "@/components/refused"
import { Entry, FoldedRows, Section } from "@/components/section"
import { useI18n, useT } from "@/i18n"
import { alertsOf, type Alert } from "@/model/alerts"
import { behaviorHealth, findingsOf, firstOf, healthOf, sourceState } from "@/model/findings"
import { problemText } from "@/model/problem"
import type { Service } from "@/model/service"
import { missedIn, severityHealth, severityIn } from "@/model/vulnerabilities"
import type { ServicePlace } from "@/routes/search"
import { LogsButton, NewVersion } from "@/routes/service/status-card"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { ToggleGroup, ToggleGroupItem } from "@zeabur-oss/design-system/components/toggle-group"

type OnTab = (place: ServicePlace) => void

type Scan = UseQueryResult<Schemas.ServiceVulnerabilities>
type Runtime = UseQueryResult<Schemas.RuntimeAlerts>

const stateOf = ({ data, isError }: Scan | Runtime) => sourceState(data, isError)

function useFindings(project: string, service: Service) {
  const scan = useQuery(serviceVulnerabilitiesQuery(project, service.kind, service.name))
  const runtime = useQuery(projectAlertsQuery(project))
  const alerts = alertsOf(runtime.data?.items ?? [], service)
  return { scan, runtime, alerts, findings: findingsOf(alerts, scan.data) }
}

/** What no scan covers yet; undefined when that is nothing, or not known. */
function useUnscanned({ data }: Scan) {
  const t = useT()
  const missed = data && missedIn(data)
  if (missed === "unscanned") return t("vuln.unscanned", t("common.list", data?.unscanned ?? []))
  return missed === "notScanned" ? t("findings.waiting") : undefined
}

/** The worst of what was found, and what was not checked; nothing when all was and nothing is wrong. */
export function SecurityFact({
  project,
  service,
  onTab,
}: {
  project: string
  service: Service
  onTab: OnTab
}) {
  const t = useT()
  const { scan, runtime, findings } = useFindings(project, service)
  const unread = [stateOf(scan), stateOf(runtime)].some(
    (state) => state === "unread" || state === "partial",
  )
  const unscanned = useUnscanned(scan)
  const found = healthOf(findings) !== undefined
  if (!found && !unread && !unscanned) return null
  return (
    <OverviewFact label={t("findings.title")}>
      <LineButton onClick={() => onTab("findings")}>
        {found ? (
          <FindingsLine findings={findings} note={unscanned} />
        ) : unread ? (
          t("findings.unread")
        ) : (
          unscanned
        )}
      </LineButton>
    </OverviewFact>
  )
}

export function FindingsView({
  project,
  service,
  onTab,
}: {
  project: string
  service: Service
  onTab: OnTab
}) {
  const t = useT()
  const { scan, runtime, alerts, findings } = useFindings(project, service)
  const unscanned = useUnscanned(scan)
  if (stateOf(scan) === "loading" || stateOf(runtime) === "loading")
    return <LoadingRows label={t("common.loading")} rows={4} />
  const { vulnerabilities = [], secrets = [], scannedAt } = scan.data ?? {}
  const several = new Set([...vulnerabilities, ...secrets].map((f) => f.container)).size > 1
  return (
    <div className="@container flex flex-col gap-6">
      <div className="flex flex-col items-start gap-3">
        <button
          type="button"
          onClick={() => onTab("overview")}
          className="flex items-center gap-1.5 rounded text-xs font-medium text-secondary hover:text-main"
        >
          <ArrowLeftIcon aria-hidden="true" className="size-3.5" />
          {t("tab.overview")}
        </button>
        <h2 className="text-lg font-semibold text-main">{t("findings.title")}</h2>
      </div>
      {stateOf(scan) === "absent" && stateOf(runtime) === "absent" ? (
        <NoChecks />
      ) : (
        <OverviewCard>
          <State
            first={firstOf(findings, vulnerabilities.filter((v) => v.fixedVersion).length)}
            scan={scan}
            runtime={runtime}
            health={healthOf(findings)}
            actions={{
              behavior: <LogsButton project={project} onTab={onTab} />,
              image: <NewVersion project={project} service={service} onTab={onTab} />,
            }}
          />
          <OverviewFacts>
            <Unchecked label={t("findings.images")} source={scan} pending={unscanned} />
            <Unchecked label={t("findings.behavior")} source={runtime} />
          </OverviewFacts>
        </OverviewCard>
      )}
      {alerts.length > 0 ? <Behaviors alerts={alerts} full={runtime.data?.full} /> : null}
      {secrets.length > 0 ? <Secrets secrets={secrets} several={several} /> : null}
      {vulnerabilities.length > 0 ? (
        <Vulnerabilities found={vulnerabilities} several={several} scannedAt={scannedAt} />
      ) : null}
    </div>
  )
}

function NoChecks() {
  const t = useT()
  return (
    <EmptyPage icon={ShieldCheckIcon} title={t("findings.absent")}>
      <Link to="/cluster/security" className={buttonVariants({ variant: "outline", size: "sm" })}>
        {t("findings.install")}
      </Link>
    </EmptyPage>
  )
}

/** Why nothing is said about the service: not checked yet, not readable, or nothing is wrong. */
function silence(scan: Scan, runtime: Runtime) {
  const states = [stateOf(scan), stateOf(runtime)]
  if (states.includes("unread") || states.includes("partial")) return "unread"
  const missed = states[0] === "read" && scan.data && missedIn(scan.data)
  if (missed) return missed === "unscanned" ? "someWaiting" : "waiting"
  return "none"
}

function State({
  first,
  scan,
  runtime,
  health = "idle",
  actions,
}: {
  first: ReturnType<typeof firstOf>
  scan: Scan
  runtime: Runtime
  health: ReturnType<typeof healthOf>
  actions: { behavior: ReactNode; image: ReactNode }
}) {
  const t = useT()
  if (first)
    return (
      <OverviewState
        health={health}
        word={t(`findings.first.${first}`)}
        since={t(`findings.first.${first}.next`)}
        actions={first === "behavior" ? actions.behavior : first === "noFix" ? null : actions.image}
      />
    )
  return <NoFindings why={silence(scan, runtime)} scannedAt={scan.data?.scannedAt} />
}

const silenceHealth = { none: "ok", unread: "warn", waiting: "idle", someWaiting: "idle" } as const

function NoFindings({
  why,
  scannedAt,
}: {
  why: ReturnType<typeof silence>
  scannedAt?: string | null
}) {
  const t = useT()
  const about = {
    none: scannedAt ? (
      <>
        {t("vuln.scanned")}
        <Ago iso={scannedAt} />
      </>
    ) : undefined,
    waiting: t("findings.waiting.why"),
    someWaiting: t("findings.waiting.why"),
    unread: undefined,
  }
  return (
    <OverviewState health={silenceHealth[why]} word={t(`findings.${why}`)} since={about[why]} />
  )
}

/** What one of the two sources can't tell; nothing for one that answered. */
function Unchecked({
  label,
  source,
  pending,
}: {
  label: string
  source: Scan | Runtime
  /** It answered, and this is what it has not looked at yet. */
  pending?: string
}) {
  const { t, locale } = useI18n()
  const state = stateOf(source)
  if (state === "read" && !pending) return null
  const { error, errors = [] } = source.data ?? {}
  return (
    <OverviewFact label={label}>
      <FactValue>
        {state === "absent" ? (
          t("findings.notInstalled")
        ) : state === "read" ? (
          pending
        ) : source.data ? (
          <UnreadKinds errors={error ? [error, ...errors] : errors} />
        ) : (
          problemText(t, locale, toProblem(source.error)).headline
        )}
      </FactValue>
    </OverviewFact>
  )
}

function Behaviors({ alerts, full }: { alerts: Alert[]; full?: boolean }) {
  const t = useT()
  const [opened, setOpened] = useState<Alert>()
  return (
    <Section id="suspicious-behavior" title={t("findings.suspicious")}>
      <FoldedRows items={alerts} limit={5} keyOf={alertKey}>
        {(alert) => (
          <Entry
            health={behaviorHealth(alert.severity)}
            title={<Behavior rule={alert.rule} />}
            action={
              <Button variant="outline" size="sm" onClick={() => setOpened(alert)}>
                {t("components.view")}
              </Button>
            }
          >
            {alert.command ? (
              <code className="type-mono break-all text-secondary" translate="no">
                {alert.command}
              </code>
            ) : null}
            <p className="type-meta text-secondary">
              <Ago iso={alert.happenedAt} />
              {alert.count > 1 ? t("findings.times", alert.count) : null}
            </p>
          </Entry>
        )}
      </FoldedRows>
      {full ? <Note>{t("findings.full")}</Note> : null}
      {opened ? <AlertDrawer alert={opened} onClose={() => setOpened(undefined)} /> : null}
    </Section>
  )
}

const Note = ({ children }: { children: ReactNode }) => (
  <p className="px-5 py-3 type-meta text-secondary">{children}</p>
)

/** `several`: more than one container of the service has a finding, so each row names its own. */
function Secrets({ secrets, several }: { secrets: Schemas.TrivySecret[]; several: boolean }) {
  const t = useT()
  return (
    <Section id="exposed-secrets" title={t("vuln.secrets")}>
      <FoldedRows items={secrets} limit={5} keyOf={(s) => `${s.container}/${s.file}/${s.title}`}>
        {(secret) => (
          <Entry
            health={severityHealth[severityIn(secret)]}
            title={
              <span lang="en" translate="no">
                {secret.title}
              </span>
            }
          >
            <p className="type-mono break-all text-secondary" translate="no">
              {secret.file}
            </p>
            {several ? <Container name={secret.container} /> : null}
          </Entry>
        )}
      </FoldedRows>
      <Note>{t("findings.secretsRead")}</Note>
    </Section>
  )
}

function Vulnerabilities({
  found,
  several,
  scannedAt,
}: {
  found: Schemas.TrivyVulnerability[]
  several: boolean
  scannedAt?: string | null
}) {
  const t = useT()
  const fixable = found.filter((v) => v.fixedVersion)
  const [all, setAll] = useState(false)
  const choice = fixable.length > 0 && fixable.length < found.length
  return (
    <Section id="vulnerabilities" title={t("vuln.label")}>
      {choice ? (
        <div className="px-5 py-3">
          <ToggleGroup
            variant="segmented"
            aria-label={t("vuln.label")}
            value={[all ? "all" : "fixable"]}
            onValueChange={([next]) => setAll(next === "all")}
          >
            <ToggleGroupItem value="fixable">
              {t("findings.fixable", fixable.length)}
            </ToggleGroupItem>
            <ToggleGroupItem value="all">{t("findings.all", found.length)}</ToggleGroupItem>
          </ToggleGroup>
        </div>
      ) : null}
      <FoldedRows
        items={choice && !all ? fixable : found}
        limit={20}
        keyOf={(v) => `${v.container}/${v.id}/${v.package}/${v.installedVersion}`}
      >
        {(vulnerability) => <Vulnerability found={vulnerability} several={several} />}
      </FoldedRows>
      {scannedAt ? (
        <Note>
          {t("vuln.scanned")}
          <Ago iso={scannedAt} />
        </Note>
      ) : null}
    </Section>
  )
}

function Vulnerability({
  found,
  several,
}: {
  found: Schemas.TrivyVulnerability
  several: boolean
}) {
  const t = useT()
  const severity = severityIn(found)
  return (
    <Entry
      health={severityHealth[severity]}
      title={
        <>
          <span translate="no">{found.package}</span>{" "}
          <span className="type-meta font-normal text-secondary">
            {t(`vuln.severity.${severity}`)}
          </span>
        </>
      }
      action={<Advisory found={found} />}
    >
      <p className="text-secondary">
        {found.fixedVersion ? (
          <span className="type-mono break-all" translate="no">
            <span className="sr-only">
              {t("vuln.fixed", found.installedVersion, found.fixedVersion)}
            </span>
            <span aria-hidden="true">{`${found.installedVersion} → ${found.fixedVersion}`}</span>
          </span>
        ) : (
          t("vuln.unfixed", found.installedVersion)
        )}
      </p>
      <p className="break-words text-secondary" lang="en" translate="no">
        {found.title}
      </p>
      {several ? <Container name={found.container} /> : null}
    </Entry>
  )
}

function Advisory({ found: { id, link } }: { found: Schemas.TrivyVulnerability }) {
  const t = useT()
  if (!link)
    return (
      <span className="type-meta text-secondary" translate="no">
        {id}
      </span>
    )
  return (
    <a
      href={link}
      target="_blank"
      rel="noreferrer noopener"
      className="flex items-center gap-1 rounded type-meta text-secondary hover:text-main"
      translate="no"
    >
      {id}
      <ArrowUpRightIcon aria-hidden="true" className="size-3.5" />
      <span className="sr-only">{t("settings.opensInNewTab")}</span>
    </a>
  )
}

function Container({ name }: { name: string }) {
  const t = useT()
  return <p className="type-meta text-secondary">{t("vuln.container", name)}</p>
}
