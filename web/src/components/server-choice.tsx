import { Section } from "@zeabur-oss/design-system/components/section"
import { useId } from "react"
import { StatusDot } from "@/components/status"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Card } from "@zeabur-oss/design-system/components/card"
import { FoldedRows } from "@/components/folded"
// Which servers a service or a database may use: the line in its settings, and the drawer.
import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"

import { isUnread, isStatus, type Schemas } from "@/api/client"
import { serviceServersQuery, type PlacedResource } from "@/api/service-servers"
import { PlannedYaml } from "@/components/plan/planned-objects"
import { FormField } from "@/components/form-field"

import { SettingButton, SettingDrawer, SettingRow, useReadOnly } from "@/components/setting-rows"
import { useT, type Translate } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
import { someNames } from "@/lib/some-names"
import { labelText } from "@/model/reservation"
import {
  canUseLabels,
  changedChoice,
  concludes,
  isDataUnknown,
  isEmpty,
  isPlain,
  isSettled,
  isTaken,
  labelsOf,
  namesSome,
  serversForm,
  tickAll,
  tickServer,
  toggleLabel,
  type Choice,
  type Conclusion,
  type ServersForm,
} from "@/model/service-servers"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Select } from "@zeabur-oss/design-system/components/select"

type Servers = Schemas.ServiceServers
type Server = Schemas.ServiceServer

/** The object whose servers are chosen: a workload, or the resource of a database's operator. */
export interface Placed {
  project: string
  resource: PlacedResource
  name: string
}

export const serversChange = (
  { resource }: Servers,
  name: string,
  choice: Choice,
): Schemas.Change => ({ op: "servers", resource, name, choice })

/** The row. `chosen` is what waits to be applied; `onChoose` gets a choice that differs from the one
 * in the cluster, or nothing when the person goes back to it. */
export function ServersRow({
  placed,
  chosen,
  onChoose,
}: {
  placed: Placed
  chosen?: Choice
  onChoose: (servers: Servers, choice?: Choice) => void
}) {
  const t = useT()
  const readOnly = useReadOnly()
  const [open, setOpen] = useState(false)
  const { project, resource, name } = placed
  const read = useQuery(serviceServersQuery(project, resource, name))
  const { data } = read
  const label = t("runsOn.title")
  if (isUnread(read))
    return isStatus(read.error, 403) ? (
      <SettingRow label={label} hint={t("runsOn.forbidden")} />
    ) : null
  if (!data) return null
  if (!data.choice) return <SettingRow label={label} hint={t("runsOn.custom")} />
  const { choice: now, servers } = data
  // On one server there is nothing to choose.
  if (servers.length < 2 && isPlain(now)) return null
  const form = serversForm(chosen ?? now)
  return (
    <SettingRow
      label={label}
      hint={
        <>
          {conclusionText(t, concludes(data, form), form).title}
          {isDataUnknown(data) ? <span className="block">{t("runsOn.data.unknown")}</span> : null}
        </>
      }
    >
      {readOnly ? null : (
        <SettingButton label={`${t("common.edit")} ${label}`} onClick={() => setOpen(true)}>
          {t("common.edit")}
        </SettingButton>
      )}
      {open ? (
        <SettingDrawer
          title={t("runsOn.of", name)}
          initial={form}
          invalid={isEmpty}
          fixed={isSettled(data, form)}
          onSave={(next) => onChoose(data, changedChoice(data, next))}
          onClose={() => setOpen(false)}
        >
          {(value, set, tried) => (
            <ServersFields placed={placed} now={data} form={value} onChange={set} tried={tried} />
          )}
        </SettingDrawer>
      ) : null}
    </SettingRow>
  )
}

interface FieldsProps {
  now: Servers
  form: ServersForm
  onChange: (form: ServersForm) => void
}

function ServersFields({
  placed,
  now,
  form,
  onChange,
  tried,
}: FieldsProps & { placed: Placed; tried: boolean }) {
  const t = useT()
  const byLabel = form.by === "labels"
  const title = t(byLabel ? "runsOn.labels" : "runsOn.servers")
  return (
    <>
      {isEmpty(form) ? (
        <Missing tried={tried}>{t(byLabel ? "runsOn.emptyLabels" : "runsOn.emptyServers")}</Missing>
      ) : (
        <Concluded now={now} form={form} />
      )}
      <Section level={3} title={title}>
        {byLabel ? <Labels labels={labelsOf(now.servers)} form={form} onChange={onChange} /> : null}
        <ServerRows now={now} form={form} onChange={onChange} />
      </Section>
      {namesSome(now, form) ? <Otherwise form={form} onChange={onChange} /> : null}
      <More placed={placed} now={now} form={form} onChange={onChange} />
    </>
  )
}

/** What the person has yet to choose: a problem once they asked to add it. */
function Missing({ tried, children }: { tried: boolean; children: ReactNode }) {
  return tried ? (
    <p role="alert" className="text-fail-strong">
      {children}
    </p>
  ) : (
    <p>{children}</p>
  )
}

function Otherwise({ form, onChange }: Omit<FieldsProps, "now">) {
  const t = useT()
  return (
    <FormField label={t("runsOn.otherwise")}>
      <Select
        className="w-fit"
        value={form.otherwise}
        onValueChange={(value) =>
          onChange({ ...form, otherwise: value === "useAnother" ? "useAnother" : "wait" })
        }
        items={(["wait", "useAnother"] as const).map((value) => ({
          value,
          label: t(`runsOn.otherwise.${value}`),
        }))}
      />
    </FormField>
  )
}

/** The other way to choose, and the YAML of what changes. */
function More({ placed, now, form, onChange }: FieldsProps & { placed: Placed }) {
  const t = useT()
  const [yaml, setYaml] = useState(false)
  const byLabel = form.by === "labels"
  const next = changedChoice(now, form)
  return (
    <>
      <div className="-ms-3 flex flex-wrap gap-2 empty:hidden">
        {canUseLabels(now, form) ? (
          <Button
            type="button"
            variant="ghost"
            onClick={() => onChange({ ...form, by: byLabel ? "servers" : "labels" })}
          >
            {t(byLabel ? "runsOn.byServer" : "runsOn.byLabel")}
          </Button>
        ) : null}
        {next ? (
          <Button type="button" variant="ghost" aria-expanded={yaml} onClick={() => setYaml(!yaml)}>
            {t(yaml ? "runsOn.yaml.hide" : "runsOn.yaml")}
          </Button>
        ) : null}
      </div>
      {yaml && next ? (
        <PlannedYaml project={placed.project} changes={[serversChange(now, placed.name, next)]} />
      ) : null}
    </>
  )
}

function conclusionText(
  t: Translate,
  conclusion: Conclusion,
  form: ServersForm,
): { title: string; why: string } {
  const { type, names, apart } = conclusion
  const list = someNames(t, names)
  switch (type) {
    case "data":
      return { title: t("runsOn.data", list), why: t("runsOn.data.why", list) }
    case "unmatched":
      return {
        title: t("runsOn.unmatched"),
        why: t(form.otherwise === "wait" ? "runsOn.unmatched.wait" : "runsOn.unmatched.other"),
      }
    case "any":
    case "only":
    case "prefer":
      return {
        title: type === "any" ? t("runsOn.any") : t(`runsOn.${type}`, list),
        why: apart ? t("runsOn.data.why", apart) : usually(t, conclusion, list),
      }
  }
}

function usually(t: Translate, { type, names, included }: Conclusion, list: string): string {
  if (type === "prefer") return t("runsOn.prefer.why")
  if (type === "only")
    return names.length === 1 ? t("runsOn.only.one", list) : t("runsOn.only.many")
  if (names.length === 0) return t("runsOn.any.later")
  return t(included ? "runsOn.any.with" : "runsOn.any.without", list)
}

function Concluded({ now, form }: Omit<FieldsProps, "onChange">) {
  const t = useT()
  const conclusion = concludes(now, form)
  const unknown = isDataUnknown(now)
  const { title, why } = conclusionText(t, conclusion, form)
  const { type, names, apart } = conclusion
  const risky =
    apart !== undefined ||
    unknown ||
    type === "unmatched" ||
    type === "data" ||
    (type === "only" && names.length === 1)
  return (
    <div aria-live="polite">
      <Card>
        <ListRow
          as="div"
          leading={<StatusDot health={risky ? "warn" : "ok"} />}
          title={title}
          description={
            <div className="flex min-w-0 flex-col gap-0.5">
              <p className="text-pretty text-secondary">{why}</p>
              {unknown ? <p className="text-secondary">{t("runsOn.data.unknown")}</p> : null}
            </div>
          }
        />
      </Card>
    </div>
  )
}

function Labels({
  labels,
  form,
  onChange,
}: {
  labels: [string, string][]
  form: ServersForm
  onChange: (form: ServersForm) => void
}) {
  return (
    <div className="flex max-h-40 flex-wrap gap-2 overflow-y-auto">
      {labels.map(([key, value]) => {
        const text = labelText(key, value)
        const on = form.labels[key] === value
        return (
          <Button
            key={text}
            type="button"
            variant={on ? "default" : "secondary"}
            aria-pressed={on}
            onClick={() => onChange(toggleLabel(form, key, value))}
          >
            <span className="type-mono" translate="no">
              {text}
            </span>
          </Button>
        )
      })}
    </div>
  )
}

const ROWS_SHOWN = 8

function ServerRows({ now, form, onChange }: FieldsProps) {
  const t = useT()
  const words = useServerWords(now, form)
  const { servers, dataOn, everywhere } = now
  const byLabel = form.by === "labels"
  const gone = byLabel ? [] : form.ticked.filter((name) => !servers.some((s) => s.name === name))
  const fixed = (server: Server) => {
    if (byLabel) return true
    if (dataOn) return server.name !== dataOn || isTaken(server, form)
    return everywhere && form.all && server.reserved
  }
  return (
    <Card>
      {byLabel || dataOn ? null : (
        <ServerRow
          name={t("runsOn.all")}
          about={t("runsOn.any.later")}
          checked={form.all}
          onTick={(on) => onChange(tickAll(form, servers, on))}
        />
      )}
      <FoldedRows items={servers} limit={ROWS_SHOWN} keyOf={(server) => server.name}>
        {(server) => (
          <ServerRow
            as="li"
            name={<span translate="no">{server.name}</span>}
            about={words(server)}
            checked={isTaken(server, form) && (!dataOn || server.name === dataOn)}
            disabled={fixed(server)}
            onTick={(on) => onChange(tickServer(form, servers, server.name, on))}
          />
        )}
      </FoldedRows>
      {gone.map((name) => (
        <ServerRow
          key={name}
          name={<span translate="no">{name}</span>}
          about={t("runsOn.server.gone")}
          checked
          onTick={() => onChange(tickServer(form, servers, name, false))}
        />
      ))}
    </Card>
  )
}

/** What a person needs to know of a server to tick it. */
function useServerWords({ dataOn, everywhere }: Servers, form: ServersForm) {
  const t = useT()
  const { cpuRequest, memory } = useQuantityFormat()
  const data = ({ name }: Server) =>
    dataOn != null && t(name === dataOn ? "runsOn.server.data" : "runsOn.server.noData")
  const free = ({ ready, freeCpu, freeMemory }: Server) => {
    if (!ready) return t("runsOn.server.offline")
    return (
      freeCpu != null &&
      freeMemory != null &&
      t("runsOn.server.free", cpuRequest(freeCpu), memory(freeMemory))
    )
  }
  return (server: Server): string => {
    const { reserved, cordoned } = server
    const words = [
      data(server),
      form.by === "labels" && !isTaken(server, form) && t("runsOn.server.mismatch"),
      reserved && t(everywhere ? "reserve.fixed.everywhere" : "runsOn.server.reserved"),
      cordoned && t("node.word.cordoned"),
      server.here && t("runsOn.server.here"),
      free(server),
    ]
    return t(
      "runsOn.server.about",
      words.filter((word) => word !== false),
    )
  }
}

function ServerRow({
  as = "div",
  name,
  about,
  checked,
  disabled,
  onTick,
}: {
  as?: "div" | "li"
  name: ReactNode
  about: string
  checked: boolean
  disabled?: boolean
  onTick: (on: boolean) => void
}) {
  const id = useId()
  return (
    <ListRow
      as={as}
      leading={
        <Checkbox
          aria-labelledby={`${id} ${id}-hint`}
          className="static after:inset-0"
          checked={checked}
          disabled={disabled}
          onCheckedChange={(on) => onTick(on === true)}
        />
      }
      title={<span id={id}>{name}</span>}
      description={<span id={id + "-hint"}>{about}</span>}
    />
  )
}
