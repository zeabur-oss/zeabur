// The replicas a service has by time of day, which KEDA keeps.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import PlusIcon from "~icons/ph/plus"
import TrashIcon from "~icons/ph/trash"

import { reading, type Schemas } from "@/api/client"
import { scalingQuery } from "@/api/queries"
import { FormField } from "@/components/form-field"
import { usePages } from "@/components/gate"
import { FactValue, OverviewFact } from "@/components/overview-card"
import { useHold } from "@/components/plan/draft"
import { useEdit } from "@/components/plan/use-edit"
import { SettingButton, SettingDrawer, SettingRow, useReadOnly } from "@/components/setting-rows"
import { useInstallAlong } from "@/components/use-install-along"
import { ZoneField } from "@/components/zone-field"
import { useT, type Translate } from "@/i18n"
import { clock, clockMinute } from "@/lib/backup-time"
import {
  asked,
  dayChoices,
  hoursProblems,
  lowest,
  mostDuring,
  overnight,
  sameHours,
  scalingChanges,
  scalingRule,
  scalingOf,
  scalingProblems,
  scalingValid,
  zoneOf,
  type Hours,
  type Scaling,
} from "@/model/scaling"
import type { Service } from "@/model/service"

import { Button } from "@zeabur-oss/design-system/components/button"
import { Card, CardBody } from "@zeabur-oss/design-system/components/card"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Select } from "@zeabur-oss/design-system/components/select"

const KEDA = ["keda", "KEDA"] as const

const scales = (service: Service) => service.kind === "Deployment" || service.kind === "StatefulSet"

/** The rule that sets the service's replicas, and what the person can do without one. */
export function useScaling(project: string, service: Service) {
  const read = reading(useQuery({ ...scalingQuery(project), enabled: scales(service) }))
  const data = read.state === "known" ? read.data : undefined
  const { rule, missing, unread } = data
    ? scalingRule(data, service)
    : { rule: undefined, missing: false, unread: read.state === "failed" }
  const loading = scales(service) && read.state === "loading"
  return {
    rule,
    missing,
    unread,
    names: data?.items.map((r) => r.name) ?? [],
    canCreate: !!data?.canCreate.allowed,
    known: read.state === "known",
    loading,
    /** Only a known absence of a rule permits a manual scale. */
    manual: !rule && !unread && !loading,
  }
}
type Rule = ReturnType<typeof useScaling>

const hoursWords = (t: Translate, hours: Hours, zone: boolean) =>
  t(
    "scaling.hours",
    t(`scaling.days.${hours.days}`),
    clock(hours.from),
    clock(hours.to),
    overnight(hours),
    Number(hours.replicas),
    zone ? hours.zone : undefined,
  )

/** What else asks for replicas, up to `most`. */
function othersWords(t: Translate, others: Schemas.ScaleTrigger[], most: string): string {
  const sources = others.map(({ type, metadata, metricType }) => {
    if (type === "cron") return t("scaling.schedule")
    if ((type === "cpu" || type === "memory") && metricType === "Utilization" && metadata.value)
      return t(`scaling.${type}`, metadata.value)
    return t("scaling.events", type)
  })
  return t("scaling.upTo", most, sources)
}

/** The hours when a service has another number of replicas than the one in the row above. */
export function ScalingRow({
  project,
  service,
  replicas,
  onApplied,
}: {
  project: string
  service: Service
  /** The replicas at other times, as the row above has them. */
  replicas: string
  /** The replicas at other times are applied with the hours. */
  onApplied: () => void
}) {
  const t = useT()
  const readOnly = useReadOnly()
  const scaling = useScaling(project, service)
  const mayInstall = usePages(["components"]).open
  if (!scales(service) || !scaling.known) return null
  const setting = <ScalingSetting {...{ service, scaling, replicas, onApplied }} />
  if (scaling.rule) return setting
  if (readOnly || scaling.unread) return null
  if (scaling.missing && !mayInstall)
    return <SettingRow label={t("scaling.title")} hint={t("scaling.askInstall")} />
  if (!scaling.canCreate)
    return <SettingRow label={t("scaling.title")} hint={t("scaling.askCreate")} />
  return setting
}

/** The rule as edited, which waits in the draft once it differs. */
function useScalingEdit(
  service: Service,
  { rule, names, missing }: Rule,
  otherwise: string,
  onApplied: () => void,
) {
  const t = useT()
  const readOnly = useReadOnly()
  const now = service.replicas?.desired ?? 1
  const stored = scalingOf(rule, now)
  // One edit for each field, so that the others follow the cluster.
  const hours = useEdit(stored.hours)
  const maximum = useEdit(stored.maximum)
  const value = {
    ...stored,
    hours: hours.value,
    maximum: maximum.value,
    otherwise: otherwise.trim(),
  }
  /** Takes over what differs from `shown`, the values that the person started from. */
  const set = (next: Scaling, shown: Scaling) => {
    if (!sameHours(next.hours, shown.hours)) hours.set(next.hours)
    if (next.maximum !== shown.maximum) maximum.set(next.maximum)
  }
  const workload = { kind: service.kind, name: service.name }
  const changes = readOnly ? [] : scalingChanges(workload, rule, now, value, names)
  const words = scalingWords(t, value)
  const changed = changes.length > 0
  useHold(
    "scaling",
    changed
      ? {
          changes,
          part: "compute",
          said: [{ name: t("scaling.title") }],
          notes: isScaled(value) ? [...words, t("scaling.atOtherTimes", value.otherwise)] : words,
          // The server knows the kind of object only once the component runs.
          blocked: missing ? t("scaling.waiting") : invalidWords(t, value),
          scope: { ops: ["create", "edit", "delete", "scale"], workload },
          applied: () => {
            hours.applied()
            maximum.applied()
            onApplied()
          },
        }
      : undefined,
  )
  return { value, set, words, changed }
}

/** Why the draft cannot be saved: the row above can ask for more than the hours allow. */
const invalidWords = (t: Translate, value: Scaling) =>
  scalingValid(value) ? undefined : t("form.computeBlocked")

function ScalingSetting({
  service,
  scaling,
  replicas,
  onApplied,
}: {
  service: Service
  scaling: Rule
  replicas: string
  onApplied: () => void
}) {
  const t = useT()
  const readOnly = useReadOnly()
  const { rule } = scaling
  const { value, set, words, changed } = useScalingEdit(service, scaling, replicas, onApplied)
  const install = useInstallAlong(...KEDA)
  const [opened, setOpened] = useState<Scaling>()
  const label = t("scaling.title")
  const some = isScaled(value)
  return (
    <SettingRow
      label={label}
      hint={
        <>
          {words.map((line) => (
            <span key={line} className="block">
              {line}
            </span>
          ))}
          {rule && !changed ? <State rule={rule} /> : null}
        </>
      }
    >
      {readOnly ? null : (
        <SettingButton
          label={some ? `${t("common.edit")} ${label}` : undefined}
          onClick={() => setOpened(value)}
        >
          {t(some ? "common.edit" : "scaling.addHours")}
        </SettingButton>
      )}
      {opened ? (
        <ScalingDrawer
          initial={isScaled(opened) ? opened : { ...opened, hours: [newHours(opened.otherwise)] }}
          installs={scaling.missing}
          onSave={(next) => {
            set(next, opened)
            if (scaling.missing && isScaled(next)) install()
          }}
          onClose={() => setOpened(undefined)}
        />
      ) : null}
    </SettingRow>
  )
}

const isScaled = ({ hours, others }: Scaling) => hours.length + others.length > 0

/** Each of the hours and what else asks for more, a line each. */
function scalingWords(t: Translate, scaling: Scaling): string[] {
  const { hours, others, maximum } = scaling
  // Only a rule that was read has a maximum.
  if (!isScaled(scaling)) return [t(maximum ? "scaling.removed" : "scaling.none")]
  // The browser's own zone goes without saying.
  const elsewhere = zoneOf(hours) !== Intl.DateTimeFormat().resolvedOptions().timeZone
  return [
    ...hours.map((h) => hoursWords(t, h, elsewhere)),
    ...(others.length > 0 ? [othersWords(t, others, maximum)] : []),
  ]
}

function State({ rule }: { rule: Schemas.ScalingRule }) {
  const t = useT()
  if (rule.state === "failed")
    return <span className="block text-fail-strong">{t("scaling.failed", rule.message ?? "")}</span>
  return <span className="block">{t(`scaling.state.${rule.state}`)}</span>
}

const newHours = (otherwise: string): Hours => ({
  days: "weekdays",
  from: 9 * 60,
  to: 18 * 60,
  zone: Intl.DateTimeFormat().resolvedOptions().timeZone,
  replicas: String((Number(otherwise) || 0) + 1),
})

function ScalingDrawer({
  initial,
  installs,
  onSave,
  onClose,
}: {
  initial: Scaling
  /** The cluster lacks the component, which is installed with the first hours. */
  installs: boolean
  onSave: (value: Scaling) => void
  onClose: () => void
}) {
  const t = useT()
  return (
    <SettingDrawer
      title={t("scaling.title")}
      description={
        initial.otherwise === "0"
          ? t("scaling.stoppedOtherwise")
          : t("scaling.atOtherTimes", initial.otherwise)
      }
      initial={initial}
      invalid={(value) => !scalingValid(value)}
      saveLabel={installs ? t("scaling.installAndAdd") : undefined}
      onSave={onSave}
      onClose={onClose}
    >
      {(value, set) => {
        const { hours: all, others } = value
        const zone = zoneOf(all)
        const change = (index: number, hours?: Hours) =>
          set({ hours: all.flatMap((h, i) => (i === index ? (hours ?? []) : [h])) })
        return (
          <>
            {all.map((hours, index) => (
              <HoursFields
                key={index}
                hours={hours}
                most={mostDuring(value, index)}
                otherwise={Number(value.otherwise)}
                ownZone={zone === undefined}
                onChange={(patch) => change(index, { ...hours, ...patch })}
                onRemove={() => change(index)}
              />
            ))}
            <Button
              type="button"
              variant="secondary"
              className="self-start"
              onClick={() => set({ hours: [...all, all.at(-1) ?? newHours(value.otherwise)] })}
            >
              <PlusIcon aria-hidden="true" />
              {t("scaling.addHours")}
            </Button>
            {zone === undefined ? null : (
              <ZoneField
                value={zone}
                onChange={(next) => set({ hours: all.map((h) => ({ ...h, zone: next })) })}
              />
            )}
            {others.length > 0 ? (
              <FormField
                label={t("scaling.maximum")}
                hint={t("scaling.maximumHint", othersWords(t, others, value.maximum))}
                errors={
                  scalingProblems(value).maximum ? [t("scaling.badMaximum", asked(value))] : []
                }
              >
                <Input
                  mono
                  inputMode="numeric"
                  value={value.maximum}
                  onChange={(event) => set({ maximum: event.target.value })}
                />
              </FormField>
            ) : null}
            {installs ? <p className="type-meta text-secondary">{t("scaling.installs")}</p> : null}
          </>
        )
      }}
    </SettingDrawer>
  )
}

function HoursFields({
  hours,
  most,
  otherwise,
  ownZone,
  onChange,
  onRemove,
}: {
  hours: Hours
  /** The most replicas that run during them, which other hours can raise. */
  most: number
  /** The replicas at other times. */
  otherwise: number
  /** The hours differ in time zone, so each names its own. */
  ownZone: boolean
  onChange: (patch: Partial<Hours>) => void
  onRemove: () => void
}) {
  const t = useT()
  const problems = hoursProblems(hours)
  const time = (key: "from" | "to") => (
    <Input
      type="time"
      required
      value={clock(hours[key])}
      onChange={(event) => {
        const minute = clockMinute(event.target.value)
        if (minute !== undefined) onChange({ [key]: minute })
      }}
    />
  )
  return (
    <Card>
      <CardBody>
        <fieldset className="flex flex-col gap-4">
          <div className="flex items-end gap-2">
            <FormField label={t("scaling.days")} className="flex-1">
              <Select
                value={hours.days}
                onValueChange={(days) => onChange({ days })}
                items={dayChoices.map((value) => ({ value, label: t(`scaling.days.${value}`) }))}
              />
            </FormField>
            <Button
              type="button"
              variant="ghost"
              icon
              aria-label={t("scaling.removeHours", hoursWords(t, hours, ownZone))}
              onClick={onRemove}
            >
              <TrashIcon aria-hidden="true" />
            </Button>
          </div>
          <div className="grid grid-cols-2 items-start gap-4">
            <FormField label={t("scaling.from")}>{time("from")}</FormField>
            <FormField
              label={t(overnight(hours) && !problems.to ? "scaling.toNextDay" : "scaling.to")}
              errors={problems.to ? [t("scaling.sameTime")] : []}
            >
              {time("to")}
            </FormField>
          </div>
          <HoursReplicas hours={hours} most={most} otherwise={otherwise} onChange={onChange} />
          {ownZone ? (
            <ZoneField value={hours.zone} onChange={(zone) => onChange({ zone })} />
          ) : null}
        </fieldset>
      </CardBody>
    </Card>
  )
}

/** The replicas during the hours, and how many run when that is another number. */
function HoursReplicas({
  hours,
  most,
  otherwise,
  onChange,
}: {
  hours: Hours
  most: number
  otherwise: number
  onChange: (patch: Partial<Hours>) => void
}) {
  const t = useT()
  const problems = hoursProblems(hours)
  const more = !problems.replicas && !problems.to && most > Number(hours.replicas)
  return (
    <FormField
      label={t("form.replicas")}
      hint={
        more ? t(most > otherwise ? "scaling.overlapping" : "scaling.neverFewer", most) : undefined
      }
      errors={problems.replicas ? [t("scaling.badReplicas")] : []}
    >
      <Input
        mono
        inputMode="numeric"
        value={hours.replicas}
        onChange={(event) => onChange({ replicas: event.target.value })}
      />
    </FormField>
  )
}

/** The replicas of a service whose number changes on its own, on its Overview. */
export function ScalingFact({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const { rule } = useScaling(project, service)
  if (!rule) return null
  const range = t("scaling.range", String(lowest(rule)), String(rule.maximum))
  const queue = rule.queue
    ? rule.triggers.find(({ type }) => !["cron", "cpu", "memory"].includes(type))
    : undefined
  const stopped = service.replicas?.desired === 0 && rule.state === "idle"
  return (
    <OverviewFact label={t("form.replicas")}>
      <FactValue>
        {stopped
          ? t("scaling.stopped")
          : queue
            ? t("scaling.byQueue", queue.type, String(lowest(rule)), String(rule.maximum))
            : range}
      </FactValue>
    </OverviewFact>
  )
}
