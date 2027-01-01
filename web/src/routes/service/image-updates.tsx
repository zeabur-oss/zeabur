import { useQuery } from "@tanstack/react-query"
import { Select } from "@zeabur-oss/design-system/components/select"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { capabilitiesQuery } from "@/api/queries/cluster"
import { saidEdit, useDraft, useHold } from "@/components/plan/draft"
import { useEdit } from "@/components/plan/use-edit"
import { KeelRow } from "@/routes/service/keel-row"
import { useI18n, useT, type Translate } from "@/i18n"
import { missingKeel } from "@/model/git-service"
import {
  allowedPolicies,
  dayName,
  formOf,
  keptPolicy,
  policyChoices,
  policyHint,
  localMinute,
  tagOf,
  toUtc,
  updateOf,
  windowText,
  type UpdateForm,
  type When,
} from "@/model/image-updates"
import type { Service } from "@/model/service"
import { SettingRow, useReadOnly } from "@/components/setting-rows"

const hours = Array.from({ length: 24 }, (_, h) => h)
const days = [1, 2, 3, 4, 5, 6, 0]
const whens: readonly When[] = ["hourly", "daily", "weekly"]

/** Which new versions of its image a service not built from source takes on its own, and when. */
export function ImageUpdateRows({ service }: { service: Service }) {
  const t = useT()
  const capabilities = useQuery({ ...capabilitiesQuery, retry: false })
  const missing = missingKeel(capabilities.data?.items)
  const changes = useDraft()?.withHeld() ?? []
  if (!service.imageUpdates) return null
  const images = service.containers
    .filter((c) => !c.init)
    .map((c) => {
      const edit = changes.findLast(
        (change) =>
          change.op === "image" &&
          change.workload.name === service.name &&
          change.workload.kind === service.kind &&
          (!change.container || change.container === c.name),
      )
      return edit?.op === "image" ? edit.image : (c.image ?? "")
    })
  const updates = { ...service.imageUpdates, allowed: allowedPolicies(images) }
  if (updates.allowed.length === 0 && !updates.setting)
    return <SettingRow label={t("part.updates")} hint={t("imageUpdates.pinned")} />
  return (
    <>
      {missing && !updates.setting ? null : (
        <UpdatesForm service={service} updates={updates} tag={tagOf(images[0] ?? "")} />
      )}
      {missing ? (
        <KeelRow
          label={t(updates.setting ? "imageUpdates.keelLabel" : "part.updates")}
          missing={t("imageUpdates.keelMissing")}
          unavailable={t("imageUpdates.keelUnavailable")}
          install={missing.install}
        />
      ) : null}
    </>
  )
}

/** The policies to choose from, with one set outside Zeabur first. */
function usePolicies(updates: Schemas.ImageUpdates) {
  const t = useT()
  const foreign = keptPolicy(updates)
  return [
    ...(foreign ? [{ value: "other", label: t("imageUpdates.policy.other", foreign) }] : []),
    { value: "off", label: t("imageUpdates.policy.off") },
    ...policyChoices(updates).map((p) => ({ value: p, label: t(`imageUpdates.policy.${p}`) })),
  ]
}

const timed = (form: UpdateForm) => form.policy !== "off" && form.policy !== "other"

function UpdatesForm({
  service,
  updates,
  tag,
}: {
  service: Service
  updates: Schemas.ImageUpdates
  tag: string
}) {
  const { t, locale } = useI18n()
  const readOnly = useReadOnly()
  const [now] = useState(() => new Date())
  const { before, value: form, set: setForm, applied } = useEdit(formOf(updates, now))
  const set = (patch: Partial<UpdateForm>) => setForm({ ...form, ...patch })
  const workload = { kind: service.kind, name: service.name }
  const update = updateOf(updates, form, now)
  const edited =
    !readOnly && JSON.stringify(update) !== JSON.stringify(updateOf(updates, before, now))
  const items = usePolicies(updates)
  const chosen = (typed: UpdateForm) =>
    [
      items.find((item) => item.value === typed.policy)?.label,
      timed(typed) && whenWords(t, locale, typed, now),
    ]
      .filter(Boolean)
      .join(t("common.sep"))
  useHold(
    "updates",
    edited && update
      ? {
          changes: [{ op: "autoUpdate", workload, update }],
          said: [saidEdit(t("part.updates"), chosen(before), chosen(form))],
          scope: { ops: ["autoUpdate"], workload },
          applied,
        }
      : undefined,
  )
  return (
    <>
      <SettingRow
        label={t("part.updates")}
        hint={policyHint(t, updates, form, tag)}
        value={items.find((item) => item.value === form.policy)?.label}
      >
        <Select
          size="sm"
          aria-label={t("part.updates")}
          value={form.policy}
          onValueChange={(policy) => set({ policy: policy as UpdateForm["policy"] })}
          items={items}
        />
      </SettingRow>
      {timed(form) ? <WhenRow form={form} now={now} set={set} /> : null}
    </>
  )
}

const clock = (hour: number, now: Date) =>
  `${String(hour).padStart(2, "0")}:${String(localMinute(now)).padStart(2, "0")}`

const whenWords = (t: Translate, locale: string, form: UpdateForm, now: Date) =>
  [
    t(`imageUpdates.when.${form.when}`),
    form.when === "weekly" && dayName(form.day, locale),
    form.when !== "hourly" && clock(form.hour, now),
  ]
    .filter(Boolean)
    .join(" ")

/** When Keel looks: every hour, or a day and hour of the browser's, with the UTC time below. */
function WhenRow({
  form,
  now,
  set,
}: {
  form: UpdateForm
  now: Date
  set: (patch: Partial<UpdateForm>) => void
}) {
  const { t, locale } = useI18n()
  const window = toUtc(form, now)
  return (
    <SettingRow
      label={t("imageUpdates.when")}
      hint={window ? t("imageUpdates.utc", windowText(t, window)) : t("imageUpdates.hourlyHint")}
      value={whenWords(t, locale, form, now)}
    >
      <div className="flex flex-wrap gap-2">
        <Select
          size="sm"
          aria-label={t("imageUpdates.when")}
          value={form.when}
          onValueChange={(when) => set({ when: when as When })}
          items={whens.map((w) => ({ value: w, label: t(`imageUpdates.when.${w}`) }))}
        />
        {form.when === "weekly" ? (
          <Select
            size="sm"
            aria-label={t("imageUpdates.day")}
            value={String(form.day)}
            onValueChange={(day) => set({ day: Number(day) })}
            items={days.map((d) => ({ value: String(d), label: dayName(d, locale) }))}
          />
        ) : null}
        {form.when === "hourly" ? null : (
          <Select
            size="sm"
            aria-label={t("imageUpdates.hour")}
            value={String(form.hour)}
            onValueChange={(hour) => set({ hour: Number(hour) })}
            items={hours.map((h) => ({ value: String(h), label: clock(h, now) }))}
          />
        )}
      </div>
    </SettingRow>
  )
}
