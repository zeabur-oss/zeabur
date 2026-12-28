// The fields of the form that says who can use a server.
import type { Schemas } from "@/api/client"
import { FoldedNames, FoldedRows, Sheet } from "@/components/section"
import { useT, type Translate } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import {
  add,
  addable,
  isTicked,
  listed,
  tick,
  allowAll,
  buildsWait,
  otherArchitectures,
  stayingHere,
  workloadKey,
  workloadName,
  type ReservationForm,
  type Who,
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

export function WhoField({
  who,
  builds,
  onChange,
}: {
  who: Who
  /** The server can be kept for builds. */
  builds: boolean
  onChange: (who: Who) => void
}) {
  const t = useT()
  return (
    <RadioGroup
      aria-label={t("reserve.who")}
      value={who}
      onValueChange={(value: Who) => onChange(value)}
    >
      <RadioOption value="all" label={t("reserve.all")} description={t("reserve.all.hint")} />
      <RadioOption
        value="chosen"
        label={t("reserve.chosen")}
        description={t("reserve.chosen.hint")}
      />
      {builds ? (
        <RadioOption
          value="builds"
          label={t("reserve.builds")}
          description={t("reserve.builds.hint")}
        />
      ) : null}
    </RadioGroup>
  )
}

/** Every build waits, and what makes them run again. */
export function BuildsWaiting({
  builds,
  offered,
}: {
  builds: Schemas.Reservation["builds"]
  /** The server can be kept for builds. */
  offered: boolean
}) {
  const t = useT()
  if (!buildsWait(builds)) return null
  return (
    <p className="text-pretty">
      {t(offered ? "reserve.builds.waiting" : "reserve.builds.waiting.one")}
    </p>
  )
}

/** The services that run on a server for builds, and what its images don't run on. */
export function ForBuilds({
  node,
  servers,
  services,
}: {
  node: Schemas.NodeView
  servers: Schemas.NodeView[]
  services: Schemas.Reservation["services"] | undefined
}) {
  const t = useT()
  const others = otherArchitectures(node, servers)
  const here = stayingHere(services ?? [])
  return (
    <>
      {others.length > 0 ? (
        <p className="text-pretty">{t("reserve.builds.architecture", node.architecture, others)}</p>
      ) : null}
      {here.length > 0 ? (
        <section aria-label={t("reserve.builds.here")} className="flex min-w-0 flex-col gap-1">
          <h3 className="text-sm font-medium text-main">{t("reserve.builds.here")}</h3>
          <p className="text-pretty text-secondary">{t("reserve.builds.here.why")}</p>
          <FoldedNames names={here.map(workloadName)} />
        </section>
      ) : null}
    </>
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
    <section aria-label={t("reserve.services")} className="flex min-w-0 flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
        <h3 className="text-sm font-medium text-main">{t("reserve.services")}</h3>
        {choosable.length > 1 ? (
          <div className="-mr-2.5 flex">
            <Button
              type="button"
              variant="ghost"
              size="xs"
              disabled={ticked === choosable.length}
              onClick={() => onChange(allowAll(services, form, true))}
            >
              {t("reserve.selectAll")}
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="xs"
              disabled={ticked === 0}
              onClick={() => onChange(allowAll(services, form, false))}
            >
              {t("reserve.clearAll")}
            </Button>
          </div>
        ) : null}
      </div>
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
                ticked={isTicked(service, form)}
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

const taintText = ({ key, value, effect }: Schemas.Taint) =>
  `${key}${value ? `=${value}` : ""}:${effect}`
