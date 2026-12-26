import { EmptyLine } from "@/components/empty-page"
// The fields of the form that says who can use a server.
import { FoldedRows } from "@/components/folded"
import { Section } from "@zeabur-oss/design-system/components/section"
import { CardRow, Card } from "@zeabur-oss/design-system/components/card"
import type { Schemas } from "@/api/client"
import { useT, type Translate } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import {
  add,
  addable,
  isTicked,
  listed,
  tick,
  allowAll,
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

export type Who = "all" | "chosen"

export function WhoField({ who, onChange }: { who: Who; onChange: (who: Who) => void }) {
  const t = useT()
  return (
    <RadioGroup
      aria-label={t("reserve.who")}
      value={who}
      onValueChange={(value) => onChange(value === "chosen" ? "chosen" : "all")}
    >
      <RadioOption value="all" label={t("reserve.all")} description={t("reserve.all.hint")} />
      <RadioOption
        value="chosen"
        label={t("reserve.chosen")}
        description={t("reserve.chosen.hint")}
      />
    </RadioGroup>
  )
}

/** What other tools set on the server. */
export function Others({ now: { others, limited } }: { now: Schemas.Reservation }) {
  const t = useT()
  if (others.length === 0) return null
  return (
    <div className="flex flex-col gap-1 type-meta text-secondary">
      <p className="text-pretty">{t(limited ? "reserve.limited.hint" : "reserve.others")}</p>
      <p className="type-mono wrap-anywhere" translate="no">
        {others.map(taintText).join(", ")}
      </p>
    </div>
  )
}

const ROWS_SHOWN = 8

export function Services({ services, form, onChange }: FormProps & { services: Service[] }) {
  const t = useT()
  const rows = listed(services, form)
  const more = addable(services, form)
  const choosable = rows.filter((s) => !s.fixed)
  const ticked = choosable.filter((s) => isTicked(s, form)).length
  return (
    <Section
      level={3}
      title={t("reserve.services")}
      action={
        choosable.length > 1 ? (
          <div className="-me-3 flex">
            <Button
              type="button"
              variant="ghost"
              disabled={ticked === choosable.length}
              onClick={() => onChange(allowAll(services, form, true))}
            >
              {t("reserve.selectAll")}
            </Button>
            <Button
              type="button"
              variant="ghost"
              disabled={ticked === 0}
              onClick={() => onChange(allowAll(services, form, false))}
            >
              {t("reserve.clearAll")}
            </Button>
          </div>
        ) : null
      }
    >
      {more.length > 0 ? (
        <AddService services={more} onAdd={(s) => onChange(add(form, s.workload))} />
      ) : null}
      <Card>
        {rows.length > 0 ? (
          <FoldedRows
            items={rows}
            limit={Math.max(ROWS_SHOWN, rows.filter((s) => s.here).length)}
            keyOf={(s) => workloadKey(s.workload)}
          >
            {(service) => (
              <ServiceRow
                service={service}
                ticked={isTicked(service, form)}
                onTick={(on) => onChange(tick(form, service.workload, on))}
              />
            )}
          </FoldedRows>
        ) : (
          <EmptyLine>{t("reserve.services.none")}</EmptyLine>
        )}
      </Card>
    </Section>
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
    <CardRow
      as="li"
      className="flex-row"
      label={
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
      }
    >
      <Checkbox
        id={id}
        checked={ticked}
        disabled={fixed !== undefined}
        onCheckedChange={(on) => onTick(on === true)}
        aria-describedby={`${id}-about`}
      />
    </CardRow>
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

const taintText = ({ key, value, effect }: Schemas.Taint) =>
  `${key}${value ? `=${value}` : ""}:${effect}`
