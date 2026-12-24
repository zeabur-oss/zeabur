// How many replicas KEDA gives a service, and the hours when it has more.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import PlusIcon from "~icons/ph/plus"
import TrashIcon from "~icons/ph/trash"

import type { Schemas } from "@/api/client"
import { scalingQuery } from "@/api/queries"
import { FormField } from "@/components/form-field"
import { useHold } from "@/components/plan/draft"
import { useEdit } from "@/components/plan/use-edit"
import { Fact } from "@/components/section"
import { SettingButton, SettingDrawer, SettingRow, useReadOnly } from "@/components/setting-rows"
import { useT, type Translate } from "@/i18n"
import { clock, clockMinute } from "@/lib/backup-time"
import {
  asked,
  dayChoices,
  hoursProblems,
  lowest,
  overnight,
  scalingChanges,
  scalingOf,
  scalingProblems,
  scalingValid,
  type Hours,
  type Scaling,
} from "@/model/scaling"
import type { Service } from "@/model/service"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Select } from "@zeabur-oss/design-system/components/select"

type Trigger = Schemas.ScaleTrigger

const scales = (service: Service) => service.kind === "Deployment" || service.kind === "StatefulSet"

/** KEDA's rule for the service, and whether the person can make one. */
export function useScaling(project: string, service: Service) {
  const { data } = useQuery({ ...scalingQuery(project), enabled: scales(service) })
  const items = data?.items ?? []
  return {
    rule: items.find((r) => r.workload.kind === service.kind && r.workload.name === service.name),
    names: items.map((r) => r.name),
    canCreate: scales(service) && !!data && !data.error && data.canCreate.allowed,
  }
}

const hoursWords = (t: Translate, hours: Hours) =>
  t(
    "scaling.hours",
    t(`scaling.days.${hours.days}`),
    clock(hours.from),
    clock(hours.to),
    overnight(hours),
    hours.zone,
    Number(hours.replicas),
  )

function triggerWords(t: Translate, { type, metadata, metricType }: Trigger): string {
  if (type === "cron")
    return t(
      "scaling.cron",
      metadata.start ?? "",
      metadata.end ?? "",
      metadata.timezone ?? "",
      Number(metadata.desiredReplicas),
    )
  if ((type === "cpu" || type === "memory") && metricType === "Utilization" && metadata.value)
    return t(`scaling.${type}`, metadata.value)
  return t("scaling.events", type)
}

/** The replicas of a service that KEDA scales, or the way to have more at some hours. */
export function ScalingRow({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const readOnly = useReadOnly()
  const { rule, names, canCreate } = useScaling(project, service)
  const replicas = service.replicas?.desired ?? 1
  const { value, set } = useEdit(scalingOf(rule, replicas))
  const [open, setOpen] = useState(false)
  const workload = { kind: service.kind, name: service.name }
  const changes = readOnly ? [] : scalingChanges(workload, rule, replicas, value, names)
  useHold(
    "scaling",
    changes.length > 0
      ? {
          changes,
          part: "compute",
          said: [t("scaling.title")],
          scope: { ops: ["create", "edit", "delete", "scale"], workload },
        }
      : undefined,
  )
  if (!rule && (readOnly || !canCreate)) return null
  const label = t(rule ? "form.replicas" : "scaling.title")
  const triggers = [
    ...value.hours.map((hours) => hoursWords(t, hours)),
    ...value.others.map((trigger) => triggerWords(t, trigger)),
  ]
  const most = value.others.length > 0 ? value.maximum : String(asked(value))
  return (
    <SettingRow
      label={label}
      hint={
        triggers.length > 0 ? (
          <>
            {t("scaling.range", value.otherwise, most)}
            {triggers.map((line) => (
              <span key={line} className="block">
                {line}
              </span>
            ))}
            {rule && changes.length === 0 ? <State rule={rule} /> : null}
          </>
        ) : rule ? (
          t("scaling.removed", value.otherwise)
        ) : (
          t("scaling.hint")
        )
      }
    >
      <SettingButton label={`${t("common.edit")} ${label}`} onClick={() => setOpen(true)}>
        {t(rule || triggers.length > 0 ? "common.edit" : "scaling.add")}
      </SettingButton>
      {open ? (
        <ScalingDrawer
          initial={triggers.length > 0 ? value : { ...value, hours: [newHours(replicas)] }}
          onSave={set}
          onClose={() => setOpen(false)}
        />
      ) : null}
    </SettingRow>
  )
}

function State({ rule }: { rule: Schemas.ScalingRule }) {
  const t = useT()
  if (rule.state === "failed")
    return <span className="block text-fail-strong">{t("scaling.failed", rule.message ?? "")}</span>
  return <span className="block">{t(`scaling.state.${rule.state}`)}</span>
}

const newHours = (replicas: number): Hours => ({
  days: "weekdays",
  from: 9 * 60,
  to: 18 * 60,
  zone: Intl.DateTimeFormat().resolvedOptions().timeZone,
  replicas: String(replicas + 1),
})

function ScalingDrawer({
  initial,
  onSave,
  onClose,
}: {
  initial: Scaling
  onSave: (value: Scaling) => void
  onClose: () => void
}) {
  const t = useT()
  return (
    <SettingDrawer
      title={t("scaling.title")}
      description={t("scaling.hint")}
      initial={initial}
      invalid={(value) => !scalingValid(value)}
      onSave={onSave}
      onClose={onClose}
    >
      {(value, set) => {
        const problems = scalingProblems(value)
        const last = value.hours.at(-1)
        const change = (index: number, hours?: Hours) =>
          set({ hours: value.hours.flatMap((h, i) => (i === index ? (hours ?? []) : [h])) })
        return (
          <>
            {value.hours.map((hours, index) => (
              <HoursFields
                key={index}
                hours={hours}
                onChange={(patch) => change(index, { ...hours, ...patch })}
                onRemove={() => change(index)}
              />
            ))}
            <Button
              type="button"
              variant="outline"
              size="sm"
              className="self-start"
              onClick={() =>
                set({ hours: [...value.hours, last ?? newHours(Number(value.otherwise) || 0)] })
              }
            >
              <PlusIcon aria-hidden="true" />
              {t("scaling.addHours")}
            </Button>
            <FormField
              label={t("scaling.otherwise")}
              hint={t("scaling.otherwiseHint")}
              errors={problems.otherwise ? [t("form.badReplicas")] : []}
            >
              <Input
                size="sm"
                mono
                inputMode="numeric"
                value={value.otherwise}
                onChange={(event) => set({ otherwise: event.target.value })}
              />
            </FormField>
            {value.others.length > 0 ? (
              <FormField
                label={t("scaling.maximum")}
                hint={t(
                  "scaling.others",
                  value.others.map((trigger) => triggerWords(t, trigger)),
                )}
                errors={problems.maximum ? [t("scaling.badMaximum", asked(value))] : []}
              >
                <Input
                  size="sm"
                  mono
                  inputMode="numeric"
                  value={value.maximum}
                  onChange={(event) => set({ maximum: event.target.value })}
                />
              </FormField>
            ) : null}
          </>
        )
      }}
    </SettingDrawer>
  )
}

function HoursFields({
  hours,
  onChange,
  onRemove,
}: {
  hours: Hours
  onChange: (patch: Partial<Hours>) => void
  onRemove: () => void
}) {
  const t = useT()
  const problems = hoursProblems(hours)
  const time = (key: "from" | "to") => (
    <Input
      size="sm"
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
    <fieldset className="flex flex-col gap-4 rounded-lg border border-v2-border p-4">
      <div className="flex items-end gap-2">
        <FormField label={t("scaling.days")} className="flex-1">
          <Select
            size="sm"
            value={hours.days}
            onValueChange={(days) => onChange({ days })}
            items={dayChoices.map((value) => ({ value, label: t(`scaling.days.${value}`) }))}
          />
        </FormField>
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label={t("scaling.removeHours", hoursWords(t, hours))}
          onClick={onRemove}
        >
          <TrashIcon aria-hidden="true" />
        </Button>
      </div>
      <div className="grid grid-cols-2 items-start gap-4">
        <FormField label={t("scaling.from")}>{time("from")}</FormField>
        <FormField
          label={t("scaling.to")}
          hint={overnight(hours) ? t("scaling.nextDay") : undefined}
          errors={problems.to ? [t("scaling.sameTime")] : []}
        >
          {time("to")}
        </FormField>
        <FormField
          label={t("form.replicas")}
          errors={problems.replicas ? [t("scaling.badReplicas")] : []}
        >
          <Input
            size="sm"
            mono
            inputMode="numeric"
            value={hours.replicas}
            onChange={(event) => onChange({ replicas: event.target.value })}
          />
        </FormField>
        <FormField label={t("tasks.zone")} errors={problems.zone ? [t("scaling.badZone")] : []}>
          <Input
            size="sm"
            mono
            autoComplete="off"
            value={hours.zone}
            onChange={(event) => onChange({ zone: event.target.value })}
          />
        </FormField>
      </div>
    </fieldset>
  )
}

/** Who decides the replicas, on the Overview of a service that KEDA scales. */
export function ScalingFact({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const { rule } = useScaling(project, service)
  if (!rule) return null
  const stopped = service.replicas?.desired === 0 && rule.state === "idle"
  return (
    <Fact label={t("form.replicas")}>
      {stopped
        ? t("scaling.stopped")
        : t("scaling.range", String(lowest(rule)), String(rule.maximum))}
    </Fact>
  )
}
