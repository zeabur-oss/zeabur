import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretRightIcon from "~icons/ph/caret-right"

import { unreadWhy, isUnread, type Schemas } from "@/api/client"
import { notificationsQuery, uptimeHistoryQuery, uptimeQuery } from "@/api/queries"
import { Segmented } from "@/components/bits"
import { gateOf, GateTip, useClusterAdmin, useGate } from "@/components/gate"
import { InstallAlert } from "@/components/install-alert"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { checkEvents, uptimeState, type CheckEvent, type UptimeRange } from "@/model/uptime"
import { eventWords, reasonWords, useCheckTrend } from "@/routes/service/check-words"
import { Trend } from "@/routes/service/trend"

import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card, CardBody, CardRow } from "@zeabur-oss/design-system/components/card"
import { EmptyLine } from "@zeabur-oss/design-system/components/empty"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Section } from "@zeabur-oss/design-system/components/section"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import {
  collapsibleTriggerVariants,
  collapsibleCaretVariants,
} from "@zeabur-oss/design-system/variants/collapsible"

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
    <Section
      id="domain-check"
      title={t("check.title")}
      action={read?.domain.check ? <StopCheck {...props} {...read} /> : undefined}
    >
      <Card>
        {uptime.isPending ? <Skeleton className="m-4 h-14" /> : null}
        {isUnread(uptime) ? (
          <CardBody>
            <Problem error={uptime.error} />
          </CardBody>
        ) : null}
        {read?.domain.check ? <Running {...props} {...read} /> : null}
        {read && !read.domain.check ? <Off {...props} {...read} /> : null}
      </Card>
    </Section>
  )
}

/** Words in place of a control. */
const Note = ({ children }: { children: ReactNode }) => <EmptyLine>{children}</EmptyLine>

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
      <CardBody>
        <Problem error={uptime.error} />
      </CardBody>
    )
  return (
    <>
      <CardRow label={t("check.offer")} description={t("check.offerBody")}>
        {create ? (
          <GateTip gate={gate}>
            <Button
              variant="secondary"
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
      </CardRow>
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
    <CardBody>
      <InstallAlert variant="info" text={t("uptime.missing")} components={[component]} />
    </CardBody>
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
        <Button
          variant="secondary-destructive"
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
        </Button>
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
      {uptimeState(uptime, domain) === "waiting" ? (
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
      <CardBody>
        <Problem error={uptime.error} />
      </CardBody>
    )
  const refused = domain.check?.refused
  const words = () => {
    if (refused) return t("uptime.refused", refused)
    if (asksPassword) return t("check.password")
    return uptime.health === "fail" ? t("uptime.notRunning") : undefined
  }
  const said = words()
  return said ? (
    <CardBody>
      <Alert variant="warn">
        <AlertDescription>{said}</AlertDescription>
      </Alert>
    </CardBody>
  ) : null
}

function History({ project, url, range, onRange, shown }: Props) {
  const t = useT()
  const history = useQuery(uptimeHistoryQuery(project, url, range, shown))
  const error = unreadWhy(history) ?? history.data?.metricsError
  if (error)
    return (
      <CardBody>
        <Problem error={error} />
      </CardBody>
    )
  return (
    <>
      <CardBody>
        <Section
          level={4}
          title={t("uptime.duration")}
          action={
            <Segmented
              label={t("check.range")}
              value={range}
              options={[
                { value: "24h", label: t("check.range.24h") },
                { value: "7d", label: t("check.range.7d") },
              ]}
              onChange={onRange}
            />
          }
        >
          {history.data ? (
            <Responses history={history.data} />
          ) : (
            <Skeleton className="h-44 w-full" />
          )}
        </Section>
      </CardBody>
      {history.data ? <Events history={history.data} /> : null}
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
      <ul className="divide-y divide-rule" aria-label={t("check.outages")}>
        {shown.map((event) => (
          <EventRow key={`${event.kind}/${event.start ?? ""}`} event={event} />
        ))}
      </ul>
      {more > 0 ? (
        <button
          type="button"
          className={collapsibleTriggerVariants({ variant: "row" })}
          onClick={() => setAll(true)}
        >
          <CaretDownIcon aria-hidden="true" className={collapsibleCaretVariants()} />
          {t("common.more", more)}
        </button>
      ) : null}
    </>
  )
}

function EventRow({ event }: { event: CheckEvent }) {
  const { t, locale } = useI18n()
  const { kind, end } = event
  return (
    <ListRow
      leading={<StatusDot health={kind === "down" && !end ? "fail" : "idle"} />}
      title={eventWords(t, locale, event)}
      description={kind === "down" ? reasonWords(t, event.reason) : undefined}
    />
  )
}

/** Who hears of an outage, and where to change that. */
function Told({ project }: { project: string }) {
  const t = useT()
  const channels = useQuery(notificationsQuery(project)).data?.channels
  const told = channels?.filter((c) => c.events.includes("domain-down")).map((c) => c.name)
  return (
    <EmptyLine
      action={
        <Link
          to="/projects/$project/settings"
          params={{ project }}
          hash="project-notifications"
          className={buttonVariants({ variant: "ghost", className: "-me-3" })}
        >
          {t("check.setNotifications")}
          <CaretRightIcon aria-hidden="true" />
        </Link>
      }
    >
      {told === undefined
        ? t("uptime.alerts")
        : told.length > 0
          ? t("check.tells", t("common.list", told))
          : t("check.tellsNobody")}
    </EmptyLine>
  )
}
