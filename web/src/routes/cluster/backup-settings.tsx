// The settings as one list: schedules, the notice of a failure, and the storage locations.
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { ObjectName } from "@/components/backups"
import { GateTip, type Gate } from "@/components/gate"
import { FormDrawer } from "@/components/plan/plan-drawer"
import { UnreadList } from "@/components/refused"
import { Schedule } from "@/components/schedule"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { listItems, reasonOf, unreadError } from "@/lib/status"
import { locationName } from "@/model/cluster-backup-page"
import {
  locationBadge,
  locationForm,
  locationSetup,
  mainLocation,
  mainSchedule,
  otherSchedules,
  scheduleForm,
  scheduleSetup,
} from "@/model/cluster-backups"
import { BackupCoverage } from "@/routes/cluster/backup-coverage"
import { LocationEditor, LocationView } from "@/routes/cluster/backup-location"
import type { OnPlan } from "@/routes/cluster/backup-plan"
import {
  ScheduleDestination,
  ScheduleEditor,
  ScheduleRows,
  useScope,
} from "@/routes/cluster/backup-schedule"
import { S3DestinationRows } from "@/routes/cluster/s3-destinations"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"

type Data = Schemas.ClusterBackups

export type Editing = "schedule" | "location"

interface SettingsProps {
  data: Data
  gate: Gate
  editing: Editing | undefined
  onEdit: (editing: Editing | undefined) => void
  onPlan: OnPlan
  /** Whether this list offers a backup now: the first line does when nothing is wrong. */
  runNow: boolean
}

export function Settings(props: SettingsProps) {
  const t = useT()
  return (
    <section aria-label={t("clusterBackups.settings.title")} className="flex flex-col gap-3">
      <SectionHeader title={t("clusterBackups.settings.title")} />
      <Card variant="list">
        <ul className="flex flex-col divide-y divide-main">
          <ScheduleRow {...props} />
          <OtherScheduleRows data={props.data} />
          <NoticeRow data={props.data} />
          <LocationRows {...props} />
          <S3DestinationRows />
        </ul>
      </Card>
      <details>
        <summary className="cursor-pointer type-meta font-medium text-secondary hover:text-main">
          {t("clusterBackups.settings.method")}
        </summary>
        <div className="mt-3">
          <BackupCoverage data={props.data} />
        </div>
      </details>
      <Drawers {...props} />
    </section>
  )
}

function Row({
  lead,
  title,
  sub,
  children,
}: {
  lead?: ReactNode
  title: ReactNode
  sub: ReactNode
  children?: ReactNode
}) {
  return (
    <li className="flex min-h-14 min-w-0 flex-wrap items-center gap-x-3 gap-y-2 px-4 py-2.5">
      {lead}
      <div className="flex min-w-0 flex-1 basis-48 flex-col gap-0.5">
        <span className="type-body font-medium wrap-anywhere text-main">{title}</span>
        <div className="type-meta wrap-anywhere text-secondary">{sub}</div>
      </div>
      {children ? <div className="ml-auto flex shrink-0 items-center gap-1">{children}</div> : null}
    </li>
  )
}

/** When it runs, how long it keeps them and what it covers, in one line. */
function ScheduleLine({ schedule }: { schedule: Schemas.VeleroSchedule }) {
  const t = useT()
  const scope = useScope()
  return (
    <>
      <Schedule cron={schedule.cron} />
      {[
        "",
        schedule.paused ? t("backups.paused") : undefined,
        schedule.keepDays ? t("dbBackups.keepsDays", schedule.keepDays) : undefined,
        schedule.namespaces.length === 0
          ? t("clusterBackups.settings.allProjects")
          : scope(schedule.namespaces),
      ]
        .filter((part) => part !== undefined)
        .join(t("common.sep"))}
    </>
  )
}

/** Why there is no schedule row to show. */
function useMissingSchedule(data: Data) {
  const t = useT()
  if (scheduleSetup(data) === "unread") return t("clusterBackups.scheduleUnread")
  return locationSetup(data) === "none"
    ? t("clusterBackups.needLocation")
    : t("clusterBackups.noSchedule")
}

function ScheduleRow(props: SettingsProps) {
  const t = useT()
  const { data } = props
  const schedule = mainSchedule(data)
  const missing = useMissingSchedule(data)
  const unread = unreadError(data.schedules)
  if (unread)
    return (
      <li className="px-4 py-2.5">
        <UnreadList error={unread} />
      </li>
    )
  return (
    <Row
      title={t("clusterBackups.schedule")}
      sub={schedule ? <ScheduleWith schedule={schedule} /> : missing}
    >
      <ScheduleActions {...props} />
    </Row>
  )
}

/** The schedule's line, with what Velero finds wrong in it. */
function ScheduleWith({ schedule }: { schedule: Schemas.VeleroSchedule }) {
  return (
    <>
      <ScheduleLine schedule={schedule} />
      {schedule.validationErrors.length ? (
        <span className="block text-warn-strong" translate="no">
          {schedule.validationErrors.join(" ")}
        </span>
      ) : null}
    </>
  )
}

function BackUpNow({ gate, onPlan }: Pick<SettingsProps, "gate" | "onPlan">) {
  const t = useT()
  return (
    <GateTip gate={gate}>
      <Button
        size="sm"
        variant="ghost"
        onClick={() =>
          onPlan({ op: "backupNow" }, t("clusterBackups.plan.now"), t("clusterBackups.now"))
        }
      >
        {t("clusterBackups.now")}
      </Button>
    </GateTip>
  )
}

function ScheduleActions({ data, gate, onEdit, onPlan, runNow }: SettingsProps) {
  const t = useT()
  const schedule = mainSchedule(data)
  if (!schedule) {
    if (locationSetup(data) === "none" || scheduleSetup(data) !== "none") return null
    return (
      <GateTip gate={gate}>
        <Button size="sm" variant="secondary" onClick={() => onEdit("schedule")}>
          {t("clusterBackups.step.addSchedule")}
        </Button>
      </GateTip>
    )
  }
  const action = schedule.paused ? "resume" : "pause"
  return (
    <>
      {runNow ? <BackUpNow gate={gate} onPlan={onPlan} /> : null}
      <GateTip gate={gate}>
        <Button
          size="sm"
          variant="ghost"
          onClick={() =>
            onPlan({ op: "pause", paused: !schedule.paused }, t(`clusterBackups.plan.${action}`))
          }
        >
          {t(`clusterBackups.${action}`)}
        </Button>
      </GateTip>
      <GateTip gate={gate}>
        <Button size="sm" variant="secondary" onClick={() => onEdit("schedule")}>
          {t("clusterBackups.edit")}
        </Button>
      </GateTip>
    </>
  )
}

/** Schedules set up elsewhere, or not read: listed, not edited. */
function OtherScheduleRows({ data }: { data: Data }) {
  const t = useT()
  return otherSchedules(data).map((s) => (
    <Row
      key={s.name}
      title={
        <span translate="no">
          <ObjectName link={s.object}>
            {s.zeabur ? s.name : t("clusterBackups.other", s.name)}
          </ObjectName>
        </span>
      }
      sub={
        s.error ? (
          <span className="text-fail-strong" translate="no">
            {reasonOf(s.error)}
          </span>
        ) : (
          <span className="flex flex-wrap items-center gap-x-1.5">
            <span>
              <ScheduleLine schedule={s} />
            </span>
            <ScheduleDestination data={data} schedule={s} />
          </span>
        )
      }
    />
  ))
}

function NoticeRow({ data }: { data: Data }) {
  const t = useT()
  const { notice } = data
  return (
    <Row
      title={t("clusterBackups.settings.notice")}
      sub={
        notice.state === "told"
          ? t("clusterBackups.settings.noticeTold", t("common.list", notice.channels))
          : t(
              notice.state === "nobody"
                ? "clusterBackups.settings.noticeNobody"
                : "clusterBackups.settings.noticeUnknown",
            )
      }
    >
      <Link to="/cluster/settings" className={buttonVariants({ size: "sm", variant: "secondary" })}>
        {t("clusterBackups.settings.setNotice")}
      </Link>
    </Row>
  )
}

function LocationRows({ data, gate, onEdit }: SettingsProps) {
  const t = useT()
  const unread = unreadError(data.locations)
  if (unread)
    return (
      <li className="px-4 py-2.5">
        <UnreadList error={unread} />
      </li>
    )
  const main = mainLocation(data)
  const locations = listItems(data.locations) ?? []
  return (
    <>
      {locations.map((l) => (
        <LocationRow
          key={l.name}
          data={data}
          location={l}
          gate={gate}
          onEdit={l.name === main?.name ? () => onEdit("location") : undefined}
        />
      ))}
      {locationSetup(data) === "none" ? (
        <Row title={t("clusterBackups.location")} sub={t("clusterBackups.needLocation")}>
          <GateTip gate={gate}>
            <Button size="sm" variant="secondary" onClick={() => onEdit("location")}>
              {t("clusterBackups.step.addLocation")}
            </Button>
          </GateTip>
        </Row>
      ) : null}
    </>
  )
}

/** Why it fails, else where it is. */
function locationState(
  location: Schemas.VeleroLocation,
  badge?: { health: string; label: string },
) {
  if (location.error) return reasonOf(location.error)
  if (badge && badge.health !== "ok") return badge.label
  return location.prefix ? `${location.bucket}/${location.prefix}` : location.bucket
}

function LocationRow({
  data,
  location,
  gate,
  onEdit,
}: {
  data: Data
  location: Schemas.VeleroLocation
  gate: Gate
  onEdit: (() => void) | undefined
}) {
  const t = useT()
  const badge = location.error ? undefined : locationBadge(t, location)
  const state = locationState(location, badge)
  return (
    <Row
      lead={<StatusDot health={badge?.health ?? "fail"} />}
      title={<span translate="no">{locationName(data, location)}</span>}
      sub={[t("clusterBackups.location"), state].filter(Boolean).join(t("common.sep"))}
    >
      {onEdit ? (
        <GateTip gate={gate}>
          <Button size="sm" variant="secondary" onClick={onEdit}>
            {t("clusterBackups.edit")}
          </Button>
        </GateTip>
      ) : null}
    </Row>
  )
}

function Drawers({ data, gate, editing, onEdit, onPlan }: SettingsProps) {
  const t = useT()
  const close = () => onEdit(undefined)
  const review = (...args: Parameters<OnPlan>) => {
    close()
    onPlan(...args)
  }
  if (editing === "schedule") {
    const schedule = mainSchedule(data)
    return (
      <FormDrawer onClose={close} title={t("clusterBackups.plan.schedule")} footer={undefined}>
        <div className="flex flex-col gap-5">
          {schedule ? <ScheduleRows data={data} schedule={schedule} /> : null}
          <ScheduleEditor
            initial={scheduleForm(schedule)}
            current={schedule}
            gate={gate}
            onCancel={close}
            onReview={(request) => review(request, t("clusterBackups.plan.schedule"))}
          />
        </div>
      </FormDrawer>
    )
  }
  if (editing === "location") {
    const location = mainLocation(data)
    return (
      <FormDrawer onClose={close} title={t("clusterBackups.plan.location")} footer={undefined}>
        <div className="flex flex-col gap-5">
          {location ? <LocationView location={location} keysFrom={data.keysFrom} /> : null}
          <LocationEditor
            editing={location !== undefined}
            initial={locationForm(location)}
            gate={gate}
            onCancel={close}
            onReview={(request) => review(request, t("clusterBackups.plan.location"))}
          />
        </div>
      </FormDrawer>
    )
  }
  return null
}
