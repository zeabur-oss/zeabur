// The settings as one list: schedules, the notice of a failure, and the storage locations.
import {
  CollapsibleTrigger,
  CollapsibleContent,
  Collapsible,
} from "@zeabur-oss/design-system/components/collapsible"
import { Section } from "@zeabur-oss/design-system/components/section"
import { Link } from "@tanstack/react-router"

import type { Schemas } from "@/api/client"
import { ObjectName } from "@/components/backups"
import type { Gate } from "@/components/gate"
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
import { CardBody, CardRow, Card } from "@zeabur-oss/design-system/components/card"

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
    <Section title={t("clusterBackups.settings.title")}>
      <Card>
        <ul>
          <ScheduleRow {...props} />
          <OtherScheduleRows data={props.data} />
          <NoticeRow data={props.data} />
          <LocationRows {...props} />
          <S3DestinationRows />
        </ul>
      </Card>
      <Collapsible>
        <CollapsibleTrigger>{t("clusterBackups.settings.method")}</CollapsibleTrigger>
        <CollapsibleContent keepMounted>
          <div className="mt-3">
            <BackupCoverage data={props.data} />
          </div>
        </CollapsibleContent>
      </Collapsible>
      <Drawers {...props} />
    </Section>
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
      <li>
        <CardBody>
          <UnreadList error={unread} />
        </CardBody>
      </li>
    )
  return (
    <CardRow
      as="li"
      label={t("clusterBackups.schedule")}
      description={schedule ? <ScheduleWith schedule={schedule} /> : missing}
    >
      <ScheduleActions {...props} />
    </CardRow>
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

function BackUpNow({ onPlan }: Pick<SettingsProps, "onPlan">) {
  const t = useT()
  return (
    <Button
      variant="ghost"
      onClick={() =>
        onPlan({ op: "backupNow" }, t("clusterBackups.plan.now"), t("clusterBackups.now"))
      }
    >
      {t("clusterBackups.now")}
    </Button>
  )
}

function ScheduleActions({ data, gate, onEdit, onPlan, runNow }: SettingsProps) {
  const t = useT()
  const schedule = mainSchedule(data)
  if (!gate.open) return null
  if (!schedule) {
    if (locationSetup(data) === "none" || scheduleSetup(data) !== "none") return null
    return (
      <Button variant="secondary" onClick={() => onEdit("schedule")}>
        {t("clusterBackups.step.addSchedule")}
      </Button>
    )
  }
  const action = schedule.paused ? "resume" : "pause"
  return (
    <>
      {runNow ? <BackUpNow onPlan={onPlan} /> : null}
      <Button
        variant="ghost"
        onClick={() =>
          onPlan({ op: "pause", paused: !schedule.paused }, t(`clusterBackups.plan.${action}`))
        }
      >
        {t(`clusterBackups.${action}`)}
      </Button>
      <Button variant="secondary" onClick={() => onEdit("schedule")}>
        {t("clusterBackups.edit")}
      </Button>
    </>
  )
}

/** Schedules set up elsewhere, or not read: listed, not edited. */
function OtherScheduleRows({ data }: { data: Data }) {
  const t = useT()
  return otherSchedules(data).map((s) => (
    <CardRow
      as="li"
      key={s.name}
      label={
        <span translate="no">
          <ObjectName link={s.object}>
            {s.zeabur ? s.name : t("clusterBackups.other", s.name)}
          </ObjectName>
        </span>
      }
      description={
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
    <CardRow
      as="li"
      label={t("clusterBackups.settings.notice")}
      description={
        notice.state === "told"
          ? t("clusterBackups.settings.noticeTold", t("common.list", notice.channels))
          : t(
              notice.state === "nobody"
                ? "clusterBackups.settings.noticeNobody"
                : "clusterBackups.settings.noticeUnknown",
            )
      }
    >
      <Link to="/cluster/settings" className={buttonVariants({ variant: "secondary" })}>
        {t("clusterBackups.settings.setNotice")}
      </Link>
    </CardRow>
  )
}

function LocationRows({ data, gate, onEdit }: SettingsProps) {
  const t = useT()
  const unread = unreadError(data.locations)
  if (unread)
    return (
      <li>
        <CardBody>
          <UnreadList error={unread} />
        </CardBody>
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
          onEdit={gate.open && l.name === main?.name ? () => onEdit("location") : undefined}
        />
      ))}
      {locationSetup(data) === "none" ? (
        <CardRow
          as="li"
          label={t("clusterBackups.location")}
          description={t("clusterBackups.needLocation")}
        >
          {gate.open ? (
            <Button variant="secondary" onClick={() => onEdit("location")}>
              {t("clusterBackups.step.addLocation")}
            </Button>
          ) : null}
        </CardRow>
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
  onEdit,
}: {
  data: Data
  location: Schemas.VeleroLocation
  onEdit: (() => void) | undefined
}) {
  const t = useT()
  const badge = location.error ? undefined : locationBadge(t, location)
  const state = locationState(location, badge)
  return (
    <CardRow
      as="li"
      label={
        <span className="flex items-center gap-2">
          <StatusDot health={badge?.health ?? "fail"} />
          <span translate="no">{locationName(data, location)}</span>
        </span>
      }
      description={[t("clusterBackups.location"), state].filter(Boolean).join(t("common.sep"))}
    >
      {onEdit ? (
        <Button variant="secondary" onClick={onEdit}>
          {t("clusterBackups.edit")}
        </Button>
      ) : null}
    </CardRow>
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
