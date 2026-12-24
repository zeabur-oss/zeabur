import { useQuery } from "@tanstack/react-query"
import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { uptimeQuery } from "@/api/queries"
import { Row, Rows } from "@/components/bits"
import { gateOf, GateTip, useGate } from "@/components/gate"
import { InstallAlert } from "@/components/install-alert"
import { usePlanner } from "@/components/plan/planner"
import { FormDrawer } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"
import { StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { formatAgo, formatDayTime } from "@/lib/format"
import { cn } from "@/lib/utils"
import { hostUrl, type Health } from "@/model/service"
import { uptimeState, type UptimeState } from "@/model/uptime"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

interface Props {
  project: string
  host: string
  https?: boolean
  onClose: () => void
}

/** Whether a domain answered lately, and turning its check on or off. */
export default function DomainUptimeDrawer({ project, host, https, onClose }: Props) {
  const t = useT()
  const uptime = useQuery(uptimeQuery(project, [hostUrl({ host, https })]))
  const domain = uptime.data?.domains[0]
  return (
    <FormDrawer
      onClose={onClose}
      title={t("uptime.title", host)}
      description={t("uptime.lead")}
      footer={
        uptime.data && domain ? (
          <Switch project={project} host={host} uptime={uptime.data} domain={domain} />
        ) : null
      }
    >
      <div className="flex flex-col gap-5">
        {uptime.isPending ? <Skeleton className="h-32" /> : null}
        {uptime.isError ? <Problem error={uptime.error} /> : null}
        {uptime.data && domain ? <Report uptime={uptime.data} domain={domain} /> : null}
      </div>
    </FormDrawer>
  )
}

interface Shown {
  uptime: Schemas.ProjectUptime
  domain: Schemas.DomainUptime
}

function Report({ uptime, domain }: Shown) {
  const t = useT()
  const { check, measured } = domain
  return (
    <>
      <Prober uptime={uptime} />
      {check ? <Checked check={check} metricsError={uptime.metricsError} /> : null}
      {check || measured ? (
        <Rows>
          <Now state={uptimeState(uptime, domain)} />
          {measured ? <Measured measured={measured} /> : null}
        </Rows>
      ) : (
        <p className="type-body text-secondary">{t("uptime.off")}</p>
      )}
      {check ? <p className="type-meta text-secondary">{t("uptime.alerts")}</p> : null}
    </>
  )
}

/** What keeps this check from a result. */
function Checked({
  check: { refused },
  metricsError,
}: {
  check: Schemas.UptimeCheck
  metricsError: Schemas.ProjectUptime["metricsError"]
}) {
  const t = useT()
  if (refused) return <Warning>{t("uptime.refused", refused)}</Warning>
  return metricsError ? <Problem error={metricsError} /> : null
}

const healthOf: Partial<Record<UptimeState, Health>> = { up: "ok", down: "fail" }

function Now({ state }: { state: UptimeState }) {
  const t = useT()
  return (
    <Row label={t("uptime.now")}>
      <span className="flex items-center gap-2" role="status">
        <StatusDot health={healthOf[state] ?? "idle"} />
        {t(`uptime.state.${state}`)}
      </span>
    </Row>
  )
}

/** What keeps the cluster from checking anything. */
function Prober({ uptime: { component, error, health } }: Pick<Shown, "uptime">) {
  const t = useT()
  if (component && (error?.code === 404 || health === "idle"))
    return <InstallAlert variant="info" text={t("uptime.missing")} components={[component]} />
  if (error) return <Problem error={error} />
  return health === "fail" ? <Warning>{t("uptime.notRunning")}</Warning> : null
}

const Warning = ({ children }: { children: ReactNode }) => (
  <Alert variant="warn">
    <AlertDescription>{children}</AlertDescription>
  </Alert>
)

function Measured({ measured }: { measured: Schemas.UptimeMeasured }) {
  const t = useT()
  const { locale } = useI18n()
  const { answered, duration, lastFailure, history } = measured
  const share = new Intl.NumberFormat(locale, {
    style: "percent",
    maximumFractionDigits: 2,
    // 99.996% did not always answer.
    roundingMode: "floor",
  })
  const time = new Intl.NumberFormat(locale, {
    style: "unit",
    unit: "millisecond",
    maximumFractionDigits: 0,
  })
  return (
    <>
      {duration == null ? null : (
        <Row label={t("uptime.duration")}>{time.format(duration * 1000)}</Row>
      )}
      {answered == null ? null : (
        <Row label={t("uptime.week")}>{t("uptime.answered", share.format(answered))}</Row>
      )}
      <Row label={t("uptime.lastFailure")}>
        {lastFailure ? (
          <time dateTime={lastFailure} title={formatDayTime(lastFailure, locale)}>
            {formatAgo(lastFailure, locale)}
          </time>
        ) : (
          t("uptime.noFailure")
        )}
      </Row>
      {history.length > 0 ? (
        <Row label={t("uptime.day")}>
          <History steps={history} />
        </Row>
      ) : null}
    </>
  )
}

/** One bar per half hour, red where a check failed. */
function History({ steps }: { steps: Schemas.UptimeStep[] }) {
  const t = useT()
  const { locale } = useI18n()
  const failed = steps.filter((step) => !step.up).length
  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex h-6 gap-0.5" aria-hidden="true">
        {steps.map((step) => (
          <span
            key={step.timestamp}
            title={formatDayTime(step.timestamp, locale)}
            className={cn("max-w-2 min-w-0 flex-1 rounded-xs", step.up ? "bg-ok" : "bg-fail")}
          />
        ))}
      </div>
      <p className="type-meta text-secondary">{t("uptime.failedSteps", failed, steps.length)}</p>
    </div>
  )
}

/** The change that turns the check on or off; none while the cluster can't check. */
function changeOf({ health }: Shown["uptime"], { check, create }: Shown["domain"]) {
  if (check)
    return {
      op: "delete",
      resource: { group: "operator.victoriametrics.com", version: "v1beta1", resource: "vmprobes" },
      name: check.object.name ?? "",
    } satisfies Schemas.Change
  if (!create || health === "idle") return undefined
  return { op: "create", object: create } satisfies Schemas.Change
}

function Switch({ project, host, uptime, domain }: Shown & { project: string; host: string }) {
  const t = useT()
  const planner = usePlanner(project, undefined, true)
  const inProject = useGate(project, "changeDomains")
  const others = domain.check?.others ?? []
  const change = changeOf(uptime, domain)
  if (others.length > 0)
    return (
      <p className="type-meta text-secondary">{t("uptime.others", t("common.list", others))}</p>
    )
  if (!change) return null
  // `canChange` is about creating a check; the review says when one can't be deleted.
  const gate =
    inProject.open && change.op === "create"
      ? gateOf("changeDomains", uptime.canChange, "project")
      : inProject
  const words =
    change.op === "delete"
      ? ({ title: "title.uptimeOff", button: "uptime.turnOff", variant: "secondary" } as const)
      : ({ title: "title.uptimeOn", button: "uptime.turnOn", variant: "default" } as const)
  return (
    <div className="flex justify-end">
      <GateTip gate={gate}>
        <Button
          size="sm"
          variant={words.variant}
          onClick={() => planner.plan({ title: t(words.title, host), changes: [change] })}
        >
          {t(words.button)}
        </Button>
      </GateTip>
      {planner.dialog}
    </div>
  )
}
