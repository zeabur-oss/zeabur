import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { unreadWhy, isUnread, type Schemas } from "@/api/client"
import { notificationsQuery, uptimeHistoryQuery, uptimeQuery } from "@/api/queries"
import { More, Segmented } from "@/components/bits"
import { gateOf, GateTip, useClusterAdmin, useGate } from "@/components/gate"
import { Group, GroupAction, GroupRow } from "@/components/group"
import { InstallAlert } from "@/components/install-alert"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { HistoryOff } from "@/routes/service/history-off"
import { checkEvents, uptimeState, type CheckEvent, type UptimeRange } from "@/model/uptime"
import { eventWords, reasonWords, useCheckTrend } from "@/routes/service/check-words"
import { Trend } from "@/routes/service/trend"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

interface Props {
  shown: boolean
  project: string
  host: string
  url: string
  /** The domain asks for a password, which the check does not have. */
  asksPassword: boolean
  range: UptimeRange
  onRange: (range: UptimeRange) => void
}

interface Read {
  uptime: Schemas.ProjectUptime
  domain: Schemas.DomainUptime
}

/** The check that opens the domain once a minute: its response times and when it failed. */
export function DomainCheck(props: Props) {
  const { project, url } = props
  const t = useT()
  const uptime = useQuery(uptimeQuery(project, [url], props.shown))
  const domain = uptime.data?.domains[0]
  const read = uptime.data && domain ? { uptime: uptime.data, domain } : undefined
  return (
    <Group
      id="domain-check"
      title={t("check.title")}
      action={read?.domain.check ? <StopCheck {...props} {...read} /> : undefined}
    >
      {uptime.isPending ? <Skeleton className="m-4 h-14" /> : null}
      {isUnread(uptime) ? (
        <Padded>
          <Problem error={uptime.error} />
        </Padded>
      ) : null}
      {read?.uptime.historyUnavailable === "disabled-by-admin" ? (
        <Padded>
          <HistoryOff />
        </Padded>
      ) : null}
      {read?.uptime.metricsError ? (
        <Note>
          {t(
            read.uptime.historyUnavailable === "denied" ? "history.denied" : "history.unavailable",
          )}
        </Note>
      ) : null}
      {read?.domain.check ? <Running {...props} {...read} /> : null}
      {read && !read.domain.check ? <Off {...props} {...read} /> : null}
    </Group>
  )
}

const Padded = ({ children }: { children: ReactNode }) => (
  <div className="flex flex-col gap-3 px-4 py-3">{children}</div>
)

/** Words in place of a control. */
const Note = ({ children }: { children: ReactNode }) => (
  <GroupRow title={<span className="font-normal text-secondary">{children}</span>} />
)

/** The component that checks is not in the cluster. */
const isMissing = ({ component, error, health }: Schemas.ProjectUptime) =>
  component != null && (error?.code === 404 || health === "idle")

function Off({ asksPassword, project, host, uptime, domain }: Props & Read) {
  const t = useT()
  const planner = usePlanner(project, undefined, true)
  const inProject = useGate(project, "changeDomains")
  const gate = inProject.open ? gateOf("changeDomains", uptime.canChange, "project") : inProject
  const { create } = domain
  if (asksPassword) return <Note>{t("check.password")}</Note>
  if (isMissing(uptime)) return <Missing uptime={uptime} />
  if (uptime.error)
    return (
      <Padded>
        <Problem error={uptime.error} />
      </Padded>
    )
  return (
    <>
      <GroupRow title={t("check.offer")} sub={t("check.offerBody")}>
        {create ? (
          <GateTip gate={gate}>
            <Button
              variant="secondary"
              size="sm"
              onClick={() =>
                planner.plan({
                  title: t("title.uptimeOn", host),
                  changes: [{ op: "create", object: create }],
                })
              }
            >
              {t("uptime.turnOn")}
            </Button>
          </GateTip>
        ) : null}
      </GroupRow>
      {planner.dialog}
    </>
  )
}

function Missing({ uptime: { component } }: Pick<Read, "uptime">) {
  const t = useT()
  const admin = useClusterAdmin()
  if (!component) return null
  if (!admin) return <Note>{t("check.askAdmin", component.name)}</Note>
  return (
    <Padded>
      <InstallAlert variant="info" text={t("uptime.missing")} components={[component]} />
    </Padded>
  )
}

/** A check another domain shares is not this domain's to stop. */
function StopCheck({ project, host, domain }: Props & Read) {
  const t = useT()
  const planner = usePlanner(project, undefined, true)
  const gate = useGate(project, "changeDomains")
  const { check } = domain
  if (!check || (check.others ?? []).length > 0) return null
  return (
    <>
      <GateTip gate={gate}>
        <GroupAction
          onClick={() =>
            planner.plan({
              title: t("title.uptimeOff", host),
              changes: [
                {
                  op: "delete",
                  resource: {
                    group: "operator.victoriametrics.com",
                    version: "v1beta1",
                    resource: "vmprobes",
                  },
                  name: check.object.name ?? "",
                },
              ],
            })
          }
        >
          {t("uptime.turnOff")}
        </GroupAction>
      </GateTip>
      {planner.dialog}
    </>
  )
}

function Running(props: Props & Read) {
  const { uptime, domain } = props
  const t = useT()
  const others = domain.check?.others ?? []
  if (isMissing(uptime)) return <Missing uptime={uptime} />
  return (
    <>
      <Trouble {...props} />
      {uptime.historyUnavailable && uptime.historyUnavailable !== "empty" ? null : uptimeState(
          uptime,
          domain,
        ) === "waiting" ? (
        <Note>{t("uptime.state.waiting")}</Note>
      ) : (
        <History {...props} />
      )}
      {others.length > 0 ? <Note>{t("uptime.others", t("common.list", others))}</Note> : null}
      {props.shown ? <Told project={props.project} /> : null}
    </>
  )
}

/** What keeps the check from a result. */
function Trouble({ asksPassword, uptime, domain }: Props & Read) {
  const t = useT()
  if (uptime.error)
    return (
      <Padded>
        <Problem error={uptime.error} />
      </Padded>
    )
  const refused = domain.check?.refused
  const words = () => {
    if (refused) return t("uptime.refused", refused)
    if (asksPassword) return t("check.password")
    return uptime.health === "fail" ? t("uptime.notRunning") : undefined
  }
  const said = words()
  return said ? (
    <Padded>
      <Alert variant="warn">
        <AlertDescription>{said}</AlertDescription>
      </Alert>
    </Padded>
  ) : null
}

function History({ project, url, range, onRange, shown }: Props) {
  const t = useT()
  const history = useQuery(uptimeHistoryQuery(project, url, range, shown))
  const reason = history.data?.historyUnavailable
  if (reason === "denied" || reason === "unavailable") return <Note>{t(`history.${reason}`)}</Note>
  if (reason === "disabled-by-admin")
    return (
      <Padded>
        <HistoryOff />
      </Padded>
    )
  const error = unreadWhy(history) ?? history.data?.metricsError
  if (error)
    return (
      <Padded>
        <Problem error={error} />
      </Padded>
    )
  return (
    <>
      <div className="flex min-w-0 flex-col gap-3 px-4 py-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h4 className="text-sm text-secondary">{t("uptime.duration")}</h4>
          <Segmented
            label={t("check.range")}
            value={range}
            options={[
              { value: "24h", label: t("check.range.24h") },
              { value: "7d", label: t("check.range.7d") },
            ]}
            onChange={onRange}
          />
        </div>
        {reason === "empty" ? (
          <Note>{t("history.empty")}</Note>
        ) : history.data ? (
          <Responses history={history.data} />
        ) : (
          <Skeleton className="h-44 w-full" />
        )}
      </div>
      {history.data && reason !== "empty" ? <Events history={history.data} /> : null}
    </>
  )
}

function Responses({ history }: { history: Schemas.UptimeHistory }) {
  const t = useT()
  const trend = useCheckTrend(history)
  return trend ? (
    <Trend {...trend} legend={false} />
  ) : (
    <p className="type-body text-secondary">{t("check.noResponse")}</p>
  )
}

const SHOWN = 5

function Events({ history }: { history: Schemas.UptimeHistory }) {
  const t = useT()
  const [all, setAll] = useState(false)
  const events = checkEvents(history)
  const shown = all ? events : events.slice(0, SHOWN)
  const more = events.length - shown.length
  if (events.length === 0) return <Note>{t("check.noOutage")}</Note>
  return (
    <>
      <ul className="divide-y divide-main" aria-label={t("check.outages")}>
        {shown.map((event) => (
          <EventRow key={`${event.kind}/${event.start ?? ""}`} event={event} />
        ))}
      </ul>
      {more > 0 ? (
        <div className="px-4 py-2">
          <More onClick={() => setAll(true)}>{t("common.more", more)}</More>
        </div>
      ) : null}
    </>
  )
}

function EventRow({ event }: { event: CheckEvent }) {
  const { t, locale } = useI18n()
  const { kind, end } = event
  return (
    <li>
      <GroupRow
        lead={<StatusDot health={kind === "down" && !end ? "fail" : "idle"} />}
        title={eventWords(t, locale, event)}
        sub={kind === "down" ? reasonWords(t, event.reason) : undefined}
      />
    </li>
  )
}

/** Who hears of an outage, and where to change that. */
function Told({ project }: { project: string }) {
  const t = useT()
  const channels = useQuery(notificationsQuery(project)).data?.channels
  const told = channels?.filter((c) => c.events.includes("domain-down")).map((c) => c.name)
  return (
    <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-1 bg-muted px-4 py-2.5 text-xs text-secondary">
      <p>
        {told === undefined
          ? t("uptime.alerts")
          : told.length > 0
            ? t("check.tells", t("common.list", told))
            : t("check.tellsNobody")}
      </p>
      <Link
        to="/projects/$project/settings"
        params={{ project }}
        hash="project-notifications"
        className="flex shrink-0 items-center gap-1 rounded-sm font-medium hover:text-main"
      >
        {t("check.setNotifications")}
        <CaretRightIcon aria-hidden="true" className="size-3.5" />
      </Link>
    </div>
  )
}
