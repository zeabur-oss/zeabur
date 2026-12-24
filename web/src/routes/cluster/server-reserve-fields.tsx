// The fields of the form that says who can use a server.
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { FormField, TrimmedInput } from "@/components/form-field"
import { FoldedRows, Sheet } from "@/components/section"
import { useT, type Translate } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import {
  add,
  addable,
  listed,
  tick,
  unticked,
  validKey,
  validValue,
  workloadKey,
  type ReservationForm,
} from "@/model/reservation"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import {
  Combobox,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxList,
} from "@zeabur-oss/design-system/components/combobox"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

type Service = Schemas.ReservationService
interface FormProps {
  form: ReservationForm
  onChange: (form: ReservationForm) => void
}

export function ReserveFields({
  services,
  others,
  form,
  tried,
  onChange,
}: FormProps & { services: Service[]; others: Schemas.Taint[]; tried: boolean }) {
  const t = useT()
  return (
    <>
      <RadioGroup
        aria-label={t("reserve.who")}
        value={form.who}
        onValueChange={(who) => onChange({ ...form, who: who === "chosen" ? "chosen" : "all" })}
      >
        <RadioOption value="all" label={t("reserve.all")} description={t("reserve.all.hint")} />
        <RadioOption
          value="chosen"
          label={t("reserve.chosen")}
          description={t("reserve.chosen.hint")}
        />
      </RadioGroup>
      {form.who === "chosen" ? (
        <>
          <Services services={services} form={form} onChange={onChange} />
          <Unticked
            count={unticked(services, form).length}
            now={form.now}
            onChange={(now) => onChange({ ...form, now })}
          />
          <Advanced others={others} form={form} tried={tried} onChange={onChange} />
        </>
      ) : null}
    </>
  )
}

const ROWS_SHOWN = 8

function Services({ services, form, onChange }: FormProps & { services: Service[] }) {
  const t = useT()
  const rows = listed(services, form)
  const more = addable(services, form)
  return (
    <section aria-label={t("reserve.services")} className="flex min-w-0 flex-col gap-3">
      <h3 className="text-sm font-medium text-main">{t("reserve.services")}</h3>
      {more.length > 0 ? (
        <AddService services={more} onAdd={(s) => onChange(add(form, s.workload))} />
      ) : null}
      <Sheet>
        {rows.length > 0 ? (
          <FoldedRows
            items={rows}
            limit={Math.max(ROWS_SHOWN, rows.filter((s) => s.here).length)}
            keyOf={(s) => workloadKey(s.workload)}
          >
            {(service) => (
              <ServiceRow
                service={service}
                ticked={form.ticked.has(workloadKey(service.workload))}
                onTick={(on) => onChange(tick(form, service.workload, on))}
              />
            )}
          </FoldedRows>
        ) : (
          <p className="px-5 py-4 type-body text-secondary">{t("reserve.services.none")}</p>
        )}
      </Sheet>
    </section>
  )
}

/** Why the choice for a service is not made here. */
function fixedText(t: Translate, { fixed }: Service): string | undefined {
  switch (fixed?.type) {
    case undefined:
      return undefined
    case "tool":
      return t("reserve.fixed.tool", fixed.tool)
    case "owner":
      return t("reserve.fixed.owner", kindName(t, fixed.kind), fixed.name)
    case "everywhere":
      return t("reserve.fixed.everywhere")
  }
}

function ServiceRow({
  service,
  ticked,
  onTick,
}: {
  service: Service
  ticked: boolean
  onTick: (on: boolean) => void
}) {
  const t = useT()
  const { workload, here } = service
  const id = `reserve-${workloadKey(workload)}`
  const fixed = fixedText(t, service)
  return (
    <div className="flex items-start gap-3 px-5 py-3">
      <span className="flex h-5 items-center">
        <Checkbox
          id={id}
          checked={ticked}
          disabled={fixed !== undefined}
          onCheckedChange={(on) => onTick(on === true)}
          aria-describedby={`${id}-about`}
        />
      </span>
      <label htmlFor={id} className="flex min-w-0 flex-1 flex-col type-body">
        <span className="font-medium break-words text-main" translate="no">
          {workload.name}
        </span>
        <span id={`${id}-about`} className="type-meta text-pretty text-secondary">
          <span translate="no">{workload.namespace}</span>
          {here ? `${t("common.sep")}${t("reserve.here")}` : null}
          {fixed ? <span className="block">{fixed}</span> : null}
        </span>
      </label>
    </div>
  )
}

function AddService({
  services,
  onAdd,
}: {
  services: Service[]
  onAdd: (service: Service) => void
}) {
  const t = useT()
  return (
    <Combobox
      items={services}
      value={null}
      onValueChange={(service: Service | null) => service && onAdd(service)}
      itemToStringLabel={({ workload: w }: Service) => `${w.name} ${w.namespace}`}
    >
      <ComboboxInput
        size="sm"
        aria-label={t("reserve.add")}
        placeholder={t("reserve.add")}
        spellCheck={false}
      />
      <ComboboxContent>
        <ComboboxEmpty>{t("reserve.add.empty")}</ComboboxEmpty>
        <ComboboxList>
          {(service: Service) => (
            <ComboboxItem key={workloadKey(service.workload)} value={service}>
              <span translate="no">
                {service.workload.name}
                <span className="ml-2 text-secondary">{service.workload.namespace}</span>
              </span>
            </ComboboxItem>
          )}
        </ComboboxList>
      </ComboboxContent>
    </Combobox>
  )
}

/** What happens to the replicas already here of the services not ticked. */
function Unticked({
  count,
  now,
  onChange,
}: {
  count: number
  now: boolean
  onChange: (now: boolean) => void
}) {
  const t = useT()
  if (count === 0) return null
  return (
    <section aria-label={t("reserve.unticked", count)} className="flex flex-col gap-3">
      <h3 className="text-sm font-medium text-main">{t("reserve.unticked", count)}</h3>
      <RadioGroup
        aria-label={t("reserve.unticked", count)}
        value={now ? "now" : "stay"}
        onValueChange={(value) => onChange(value === "now")}
      >
        <RadioOption value="stay" label={t("reserve.stay")} description={t("reserve.stay.hint")} />
        <RadioOption value="now" label={t("reserve.now")} description={t("reserve.now.hint")} />
      </RadioGroup>
    </section>
  )
}

const taintText = ({ key, value, effect }: Schemas.Taint) =>
  `${key}${value ? `=${value}` : ""}:${effect}`

/** The taint itself, for a server where another tool already uses one. */
function Advanced({
  others,
  form: { mark, ...form },
  tried,
  onChange,
}: FormProps & { others: Schemas.Taint[]; tried: boolean }) {
  const t = useT()
  const [open, setOpen] = useState(mark !== undefined || others.length > 0)
  const set = (next: ReservationForm["mark"]) => onChange({ ...form, mark: next })
  if (!open)
    return (
      <Button
        type="button"
        variant="ghost"
        size="sm"
        className="-ml-2 self-start"
        onClick={() => setOpen(true)}
      >
        {t("reserve.advanced")}
      </Button>
    )
  return (
    <section aria-label={t("reserve.advanced")} className="flex flex-col gap-3">
      <div className="flex min-h-8 items-center justify-between gap-3">
        <h3 className="text-sm font-medium text-main">{t("reserve.advanced")}</h3>
        {mark ? (
          <Button type="button" variant="ghost" size="sm" onClick={() => set(undefined)}>
            {t("reserve.taint.auto")}
          </Button>
        ) : (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            onClick={() => set({ key: "", value: "" })}
          >
            {t("reserve.taint.custom")}
          </Button>
        )}
      </div>
      {mark ? <Mark mark={mark} tried={tried} onChange={set} /> : null}
      {others.length > 0 ? (
        <div className="flex flex-col gap-1 type-meta text-secondary">
          <p>{t("reserve.taint.others")}</p>
          <p className="type-mono wrap-anywhere" translate="no">
            {others.map(taintText).join(", ")}
          </p>
        </div>
      ) : null}
    </section>
  )
}

function Mark({
  mark,
  tried,
  onChange,
}: {
  mark: NonNullable<ReservationForm["mark"]>
  tried: boolean
  onChange: (mark: ReservationForm["mark"]) => void
}) {
  const t = useT()
  const badKey = (tried || mark.key !== "") && !validKey(mark.key)
  const badValue = !validValue(mark.value)
  const field = { mono: true, size: "sm", autoComplete: "off", spellCheck: false } as const
  return (
    <>
      <div className="grid gap-3 sm:grid-cols-2">
        <FormField label={t("reserve.taint.key")} errors={badKey ? [t("labels.problem.key")] : []}>
          <TrimmedInput
            {...field}
            placeholder="nvidia.com/gpu"
            value={mark.key}
            onValue={(key) => onChange({ ...mark, key })}
          />
        </FormField>
        <FormField
          label={t("reserve.taint.value")}
          errors={badValue ? [t("labels.problem.value")] : []}
        >
          <TrimmedInput
            {...field}
            placeholder="present"
            value={mark.value}
            onValue={(value) => onChange({ ...mark, value })}
          />
        </FormField>
      </div>
      <p className="type-meta text-pretty text-secondary">{t("reserve.taint.hint")}</p>
    </>
  )
}
