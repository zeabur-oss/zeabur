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
import { Ago, Segmented } from "@/components/bits"
import { EmptyPage } from "@/components/empty-page"
import { Behavior } from "@/components/findings"
import { FoldedRows } from "@/components/folded"
import { LoadingRows } from "@/components/page"
import { UnreadKinds } from "@/components/refused"
import { StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { alertsOf, type Alert } from "@/model/alerts"
import { behaviorHealth, findingsOf, firstOf, healthOf, sourceState } from "@/model/findings"
import { problemText } from "@/model/problem"
import type { Service } from "@/model/service"
import { missedIn, severityHealth, severityIn } from "@/model/vulnerabilities"
import type { ServicePlace } from "@/routes/search"
import { LogsButton, NewVersion } from "@/routes/service/status-card"

import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card, CardBody } from "@zeabur-oss/design-system/components/card"
import { Facts, Fact } from "@zeabur-oss/design-system/components/facts"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Section } from "@zeabur-oss/design-system/components/section"
import {
  SummaryCard,
  SummaryCardMain,
  SummaryCardStatus,
  SummaryCardWord,
  SummaryCardSince,
  SummaryCardActions,
} from "@zeabur-oss/design-system/components/summary-card"

type OnTab = (place: ServicePlace) => void

type Scan = UseQueryResult<Schemas.ServiceVulnerabilities>
type Runtime = UseQueryResult<Schemas.RuntimeAlerts>

const stateOf = ({ data, isError }: Scan | Runtime) => sourceState(data, isError)

export function useFindings(project: string, service: Service) {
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
        <Button variant="ghost" className="-ms-3" onClick={() => onTab("overview")}>
          <ArrowLeftIcon aria-hidden="true" />
          {t("tab.overview")}
        </Button>
        <h2 className="type-heading text-main">{t("findings.title")}</h2>
      </div>
      {stateOf(scan) === "absent" && stateOf(runtime) === "absent" ? (
        <NoChecks />
      ) : (
        <State
          first={firstOf(findings, vulnerabilities.filter((v) => v.fixedVersion).length)}
          scan={scan}
          runtime={runtime}
          health={healthOf(findings) ?? "idle"}
          actions={{
            behavior: <LogsButton project={project} onTab={onTab} />,
            image: <NewVersion project={project} service={service} onTab={onTab} />,
          }}
        >
          <Facts>
            <Unchecked label={t("findings.images")} source={scan} pending={unscanned} />
            <Unchecked label={t("findings.behavior")} source={runtime} />
          </Facts>
        </State>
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
      <Link to="/cluster/security" className={buttonVariants({ variant: "secondary" })}>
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

function stepOf(
  first: ReturnType<typeof firstOf>,
  { behavior, image }: { behavior: ReactNode; image: ReactNode },
) {
  if (!first || first === "noFix") return null
  return first === "behavior" ? behavior : image
}

function State({
  first,
  scan,
  runtime,
  health,
  actions,
  children,
}: {
  children: ReactNode
  first: ReturnType<typeof firstOf>
  scan: Scan
  runtime: Runtime
  health: NonNullable<ReturnType<typeof healthOf>>
  actions: { behavior: ReactNode; image: ReactNode }
}) {
  const t = useT()
  const why = silence(scan, runtime)
  const scannedAt = scan.data?.scannedAt
  const silenceHealth = {
    none: "ok",
    unread: "warn",
    waiting: "idle",
    someWaiting: "idle",
  } as const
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
  const since = first ? t(`findings.first.${first}.next`) : about[why]
  const action = stepOf(first, actions)
  return (
    <SummaryCard aria-label={t("overview.status")} aria-live="polite">
      <SummaryCardMain>
        <SummaryCardStatus tone={first ? health : silenceHealth[why]}>
          <SummaryCardWord>
            {first ? t(`findings.first.${first}`) : t(`findings.${why}`)}
          </SummaryCardWord>
        </SummaryCardStatus>
        {since ? <SummaryCardSince>{since}</SummaryCardSince> : null}
        {action ? <SummaryCardActions>{action}</SummaryCardActions> : null}
      </SummaryCardMain>
      {children}
    </SummaryCard>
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
    <Fact label={label}>
      {state === "absent" ? (
        t("findings.notInstalled")
      ) : state === "read" ? (
        pending
      ) : source.data ? (
        <UnreadKinds errors={error ? [error, ...errors] : errors} />
      ) : (
        problemText(t, locale, toProblem(source.error)).headline
      )}
    </Fact>
  )
}

function Behaviors({ alerts, full }: { alerts: Alert[]; full?: boolean }) {
  const t = useT()
  const [opened, setOpened] = useState<Alert>()
  return (
    <Section id="suspicious-behavior" title={t("findings.suspicious")}>
      <Card>
        <FoldedRows items={alerts} limit={5} keyOf={alertKey}>
          {(alert) => (
            <ListRow
              leading={<StatusDot health={behaviorHealth(alert.severity)} />}
              title={<Behavior rule={alert.rule} />}
              actions={
                <Button variant="secondary" onClick={() => setOpened(alert)}>
                  {t("components.view")}
                </Button>
              }
              description={
                <div className="flex min-w-0 flex-col gap-0.5">
                  {alert.command ? (
                    <code className="type-mono break-all text-secondary" translate="no">
                      {alert.command}
                    </code>
                  ) : null}
                  <p className="type-meta text-secondary">
                    <Ago iso={alert.happenedAt} />
                    {alert.count > 1 ? t("findings.times", alert.count) : null}
                  </p>
                </div>
              }
            />
          )}
        </FoldedRows>
        {full ? <Note>{t("findings.full")}</Note> : null}
        {opened ? <AlertDrawer alert={opened} onClose={() => setOpened(undefined)} /> : null}
      </Card>
    </Section>
  )
}

const Note = ({ children }: { children: ReactNode }) => (
  <CardBody>
    <div className="type-meta text-secondary">{children}</div>
  </CardBody>
)

/** `several`: more than one container of the service has a finding, so each row names its own. */
function Secrets({ secrets, several }: { secrets: Schemas.TrivySecret[]; several: boolean }) {
  const t = useT()
  return (
    <Section id="exposed-secrets" title={t("vuln.secrets")}>
      <Card>
        <FoldedRows items={secrets} limit={5} keyOf={(s) => `${s.container}/${s.file}/${s.title}`}>
          {(secret) => (
            <ListRow
              leading={<StatusDot health={severityHealth[severityIn(secret)]} />}
              title={
                <span lang="en" translate="no">
                  {secret.title}
                </span>
              }
              description={
                <div className="flex min-w-0 flex-col gap-0.5">
                  <p className="type-mono break-all text-secondary" translate="no">
                    {secret.file}
                  </p>
                  {several ? <ContainerName name={secret.container} /> : null}
                </div>
              }
            />
          )}
        </FoldedRows>
        <Note>{t("findings.secretsRead")}</Note>
      </Card>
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
      <Card>
        {choice ? (
          <CardBody>
            <Segmented
              label={t("vuln.label")}
              value={all ? "all" : "fixable"}
              onChange={(next) => setAll(next === "all")}
              options={[
                { value: "fixable", label: t("findings.fixable", fixable.length) },
                { value: "all", label: t("findings.all", found.length) },
              ]}
            />
          </CardBody>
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
      </Card>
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
    <ListRow
      leading={<StatusDot health={severityHealth[severity]} />}
      title={
        <>
          <span translate="no">{found.package}</span>{" "}
          <span className="type-meta font-normal text-secondary">
            {t(`vuln.severity.${severity}`)}
          </span>
        </>
      }
      actions={<Advisory found={found} />}
      description={
        <div className="flex min-w-0 flex-col gap-0.5">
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
          {several ? <ContainerName name={found.container} /> : null}
        </div>
      }
    />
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
      className={buttonVariants({ variant: "ghost" })}
      translate="no"
    >
      {id}
      <ArrowUpRightIcon aria-hidden="true" />
      <span className="sr-only">{t("settings.opensInNewTab")}</span>
    </a>
  )
}

function ContainerName({ name }: { name: string }) {
  const t = useT()
  return <p className="type-meta text-secondary">{t("vuln.container", name)}</p>
}
