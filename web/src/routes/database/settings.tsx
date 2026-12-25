// A database's settings on one page: its version, its replicas and what each gets, its disk, its
// YAML, its name and deletion. The edits wait in one bar and are reviewed together.
import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { usageQuery } from "@/api/queries"
import * as zeabur from "@/api/zeabur"
import { AmountInput } from "@/components/amount-input"
import { CopyText } from "@/components/copy-text"
import { FormField } from "@/components/form-field"
import { useGate } from "@/components/gate"
import { sentenceOf } from "@/components/plan/ops"
import { useDraftPlanner } from "@/components/plan/planner"
import type { Renaming } from "@/components/rename"
import { serversChange, ServersRow } from "@/components/server-choice"
import {
  ReadOnlySettings,
  SettingButton,
  SettingDrawer,
  SettingRow,
  SettingRows,
  SettingsGroup,
  SettingSwitch,
  useReadOnly,
  YamlRow,
} from "@/components/setting-rows"
import { ObjectYaml } from "@/components/store-detail"
import { useT, type Translate } from "@/i18n"
import { aboveLimit, isAmount, parseAmount } from "@/lib/amount"
import { useQuantityFormat } from "@/lib/quantity"
import { unreadAsWhole } from "@/lib/status"
import { dimensionOf } from "@/model/compute-edit"
import {
  amountsOf,
  commands,
  databaseAddress,
  dragonflyLeastMemory,
  engineName,
  memberChoices,
  operatorName,
  resourcesOf,
  serverContainer,
  shapeForm,
  storageFixed,
  type Amounts,
  type Database,
} from "@/model/databases"
import type { Choice } from "@/model/service-servers"
import { nameRoot, renamed } from "@/model/rename"
import { busiest } from "@/model/usage-warning"
import type { ServiceMode } from "@/routes/search"
import {
  DiskGroup,
  EditBar,
  NameAndDeletion,
  SettingsOrYaml,
  summaryOf,
  useEdits,
  WhyFixed,
} from "@/routes/store/settings"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"
import { Select } from "@zeabur-oss/design-system/components/select"

export const databaseRenaming = (database: Database): Renaming => ({
  name: database.name,
  displayName: database.displayName,
  fallback: database.name,
  tool: database.provenance.tool,
  action: "changeDatabases",
  change: (displayName) => nameRoot(databaseAddress(database), displayName),
})

interface Props {
  project: string
  database: Database
  mode?: ServiceMode
  onMode: (mode?: ServiceMode) => void
  onDelete: () => void
}

export function DatabaseSettings({ mode, onMode, ...props }: Props) {
  const { project, database } = props
  return (
    <SettingsOrYaml
      yaml={mode === "yaml"}
      onBack={() => onMode()}
      view={() => (
        <div className="flex flex-col gap-8">
          <ObjectYaml project={project} address={databaseAddress(database)} />
          {unreadAsWhole(database.errors) ? null : (
            <Commands project={project} database={database} />
          )}
        </div>
      )}
    >
      <Settings {...props} onYaml={() => onMode("yaml")} />
    </SettingsOrYaml>
  )
}

interface Values extends Amounts {
  members: number
  storage: string
  name: string
  /** The servers it may use, when the person chose others. */
  servers?: { change: Schemas.Change; choice: Choice }
}

const valuesOf = (database: Database): Values => ({
  ...amountsOf(database),
  members: database.members,
  storage: database.storage ?? "",
  name: database.displayName ?? "",
})

const amountKeys = ["memoryLimit", "cpuLimit", "cpuRequest", "memoryRequest"] as const

/** The edits that wait, what is wrong with them, and their one review. */
function useDatabaseEdit(project: string, database: Database) {
  const t = useT()
  const { before, value, change, reset } = useEdits(valuesOf(database))
  const planner = useDraftPlanner(project, reset)
  const problems = useProblems(project, database, before, value)
  const said = useSaid(database, before, value)
  const restarts = shapeChanged(before, value) || value.servers
  const stops = (amountsChanged(before, value) || value.servers) && value.members === 1
  const onReview = () =>
    planner.ask(planOf(project, database, before, value), {
      title: t("draft.title", database.name),
      summary: summaryOf(t, said),
      notes: stops ? [t("runsOn.database.single")] : [],
    })
  const bar = {
    said,
    effect: restarts ? undefined : t("draft.noRestart"),
    blocked: Object.values(problems).some(Boolean) ? t("form.computeBlocked") : undefined,
    onDiscard: reset,
    onReview,
  }
  return { value, change, problems, dialog: planner.dialog, bar }
}

function Settings({
  project,
  database,
  onYaml,
  onDelete,
}: Pick<Props, "project" | "database" | "onDelete"> & { onYaml: () => void }) {
  const t = useT()
  const gate = useGate(project, "changeDatabases")
  const renaming = databaseRenaming(database)
  const { value, change, problems, dialog, bar } = useDatabaseEdit(project, database)
  const fixed = !!renaming.tool || !gate.open
  // Its operator is another's: Zeabur changes its name, and the rest only as YAML.
  const inYaml = database.unmanaged === true
  const unread = unreadAsWhole(database.errors)
  return (
    <ReadOnlySettings value={fixed}>
      <WhyFixed tool={renaming.tool} gate={gate} />
      {inYaml && !fixed ? <ManagedByOperator database={database} onYaml={onYaml} /> : null}
      {unread ? null : (
        <ReadOnlySettings value={fixed || inYaml}>
          <Version project={project} database={database} />
          <Compute
            project={project}
            database={database}
            values={value}
            problems={problems}
            onChange={change}
          />
          <Disk project={project} database={database} values={value} onChange={change} />
        </ReadOnlySettings>
      )}
      <SettingsGroup title={t("settings.group.advanced")}>
        <YamlRow onOpen={onYaml} />
      </SettingsGroup>
      <NameAndDeletion
        renaming={renaming}
        createdAt={database.createdAt}
        name={value.name}
        onName={(name) => change({ name })}
        remove={
          inYaml ? undefined : { label: t("db.delete"), hint: t("settings.deleteHint"), onDelete }
        }
      />
      <EditBar {...bar} />
      {dialog}
    </ReadOnlySettings>
  )
}

function Disk({
  project,
  database,
  values,
  onChange,
}: {
  project: string
  database: Database
  values: Values
  onChange: (patch: Partial<Values>) => void
}) {
  const t = useT()
  const fixed = storageFixed(database.engine)
  return (
    <DiskGroup
      project={project}
      owned={database}
      label={t("db.field.storage")}
      fixed={fixed ? t("db.storage.operatorFixed", engineName(database.engine)) : undefined}
      value={values.storage}
      onChange={(storage) => onChange({ storage })}
    />
  )
}

const amountsChanged = (before: Values, value: Values) =>
  amountKeys.some((key) => value[key].trim() !== before[key])

const shapeChanged = (before: Values, value: Values) =>
  value.members !== before.members ||
  value.storage !== before.storage ||
  amountsChanged(before, value)

/** The changes of every edit, for one review. */
async function planOf(
  project: string,
  database: Database,
  before: Values,
  value: Values,
): Promise<Schemas.Draft> {
  const { members, storage } = value
  const shape = shapeChanged(before, value)
    ? await zeabur.planDatabaseShape(
        project,
        database.engine,
        database.name,
        shapeForm({
          members,
          storage,
          resources: amountsChanged(before, value) ? resourcesOf(value) : undefined,
        }),
      )
    : { changes: [], notes: [] }
  const changes = [...shape.changes]
  if (value.servers) changes.push(value.servers.change)
  if (value.name !== before.name) {
    const renaming = databaseRenaming(database)
    changes.push(renaming.change(renamed(value.name, renaming)))
  }
  return { ...shape, changes }
}

/** Each edit as `Maximum memory 256 MiB → 512 MiB`. */
function useSaid(database: Database, before: Values, value: Values): string[] {
  const t = useT()
  const { amount } = useQuantityFormat()
  const amounts = amountKeys
    .filter((key) => value[key].trim() !== before[key])
    .map((key) => {
      const none = t(key.endsWith("Limit") ? "form.unlimited" : "form.notSet")
      const word = (raw: string) => (raw.trim() ? amount(raw.trim(), dimensionOf(key)) : none)
      return t("draft.fromTo", t(`form.${key}`), word(before[key]), word(value[key]))
    })
  const said = (label: string, was: string, now: string) =>
    was === now ? [] : [t("draft.fromTo", label, was, now)]
  const size = (raw: string) => (raw ? amount(raw, "bytes") : t("form.notSet"))
  return [
    ...said(t("form.replicas"), String(before.members), String(value.members)),
    ...amounts,
    ...said(t("disk.title"), size(before.storage), size(value.storage)),
    ...(value.servers ? [sentenceOf(t, value.servers.change, () => undefined)] : []),
    ...said(
      t("part.display-name"),
      before.name || database.name,
      value.name.trim() || database.name,
    ),
  ]
}

function ManagedByOperator({ database, onYaml }: { database: Database; onYaml: () => void }) {
  const t = useT()
  const operator = operatorName({ module: database.provider, engine: database.engine })
  return (
    <SettingsGroup title={t("db.managed")}>
      <SettingRow label={t("db.managedBy", operator)} hint={t("db.managedHint")}>
        <SettingButton onClick={onYaml}>{t("db.editYaml")}</SettingButton>
      </SettingRow>
    </SettingsGroup>
  )
}

/** The version that runs, its next patch release, and whether those install on their own. */
function Version({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const planner = useDraftPlanner(project)
  const { engine, name, version, patchVersion, automaticUpdates } = database
  if (!version && automaticUpdates == null) return null
  const single = database.members === 1
  const restarts = t(single ? "db.updateSingle" : "db.updateRolling")
  const label = patchVersion ? t("components.updateTo", patchVersion) : ""
  const update = (to: string) =>
    planner.ask(zeabur.planDatabaseUpdate(project, engine, name, { version: to }), {
      title: label,
      summary: { lines: [restarts], action: label },
    })
  const automatic = t("db.automaticUpdates")
  const hint = t("db.automaticUpdatesHint", single)
  const setAutomatic = (enabled: boolean) =>
    planner.ask(zeabur.planAutomaticUpdates(project, engine, name, { enabled }), {
      title: t(enabled ? "draft.turnOn" : "draft.turnOff", automatic),
      summary: {
        lines: [enabled ? hint : t("db.automaticUpdatesOff")],
        action: t(enabled ? "action.turnOn" : "action.turnOff"),
      },
    })
  return (
    <SettingsGroup title={t("db.field.version")}>
      <SettingRows id="version">
        {version ? (
          <SettingRow
            label={`${engineName(engine)} ${version}`}
            hint={patchVersion ? restarts : undefined}
          >
            {patchVersion ? (
              <SettingButton onClick={() => update(patchVersion)}>{label}</SettingButton>
            ) : null}
          </SettingRow>
        ) : null}
        {automaticUpdates == null ? null : (
          <SettingSwitch
            label={automatic}
            hint={hint}
            checked={automaticUpdates}
            onChange={setAutomatic}
          />
        )}
      </SettingRows>
      {planner.dialog}
    </SettingsGroup>
  )
}

type Problems = Partial<Record<keyof Amounts, string>>

/** What the busiest replica uses now: cores and bytes. */
function useUse(project: string, database: Database) {
  const usage = useQuery(usageQuery(project)).data
  return busiest(database, usage).get(serverContainer[database.engine])
}

/** What is wrong with each amount: not a quantity, a reserved amount above its maximum, memory
 * below what is in use, or, for Dragonfly, below what its threads need. */
function useProblems(project: string, database: Database, before: Values, value: Values): Problems {
  const t = useT()
  const { memory } = useQuantityFormat()
  const used = useUse(project, database)?.memory
  const wrong = (key: keyof Amounts, limit?: keyof Amounts) => {
    const dimension = dimensionOf(key)
    if (!isAmount(value[key], dimension)) return t("form.badQuantity")
    return limit && aboveLimit(value[key], value[limit], dimension)
      ? t("form.requestAboveLimit")
      : undefined
  }
  const limit = parseAmount(value.memoryLimit, "bytes")
  const below =
    value.memoryLimit.trim() !== before.memoryLimit &&
    limit !== undefined &&
    used !== undefined &&
    limit <= used
      ? t("db.memoryBelowUse", memory(used))
      : undefined
  return {
    cpuRequest: wrong("cpuRequest", "cpuLimit"),
    cpuLimit: wrong("cpuLimit"),
    memoryRequest: wrong("memoryRequest", "memoryLimit"),
    memoryLimit: wrong("memoryLimit") ?? dragonflyShort(value, database.engine, t) ?? below,
  }
}

function dragonflyShort(amounts: Amounts, engine: Database["engine"], t: Translate) {
  if (engine !== "dragonfly" || !amounts.memoryLimit.trim() || !isAmount(amounts.cpuLimit, "cpu"))
    return undefined
  const least = dragonflyLeastMemory({ cpu: amounts.cpuLimit.trim() || undefined })
  return aboveLimit(least, amounts.memoryLimit, "bytes")
    ? t("db.dragonflyMemory", least)
    : undefined
}

/** How many replicas run, and the CPU and memory of each. */
function Compute({
  project,
  database,
  values,
  problems,
  onChange,
}: {
  project: string
  database: Database
  values: Values
  problems: Problems
  onChange: (patch: Partial<Values>) => void
}) {
  const t = useT()
  const { memory, millicores } = useQuantityFormat()
  const use = useUse(project, database)
  const offered = memberChoices[database.engine]
  const choices = offered.includes(database.members)
    ? offered
    : [...offered, database.members].toSorted((a, b) => a - b)
  const single = values.members === 1
  return (
    <SettingsGroup title={t("settings.group.compute")}>
      <SettingRows id="compute">
        <SettingRow
          label={t("form.replicas")}
          hint={
            single ? <span className="text-warn-strong">{t("db.singleReplica")}</span> : undefined
          }
          value={values.members}
        >
          <Select
            size="sm"
            aria-label={t("form.replicas")}
            className="w-full sm:w-28"
            value={String(values.members)}
            onValueChange={(next) => onChange({ members: Number(next) })}
            items={choices.map((n) => ({ value: String(n), label: String(n) }))}
          />
        </SettingRow>
        <LimitRow
          limit="memoryLimit"
          value={values.memoryLimit}
          hint={t("common.sentences", [
            t("form.memoryLimitHint"),
            use && t("db.usesNow", memory(use.memory)),
          ])}
          error={problems.memoryLimit}
          onChange={onChange}
        />
        <LimitRow
          limit="cpuLimit"
          value={values.cpuLimit}
          hint={t("common.sentences", [
            t("form.cpuLimitHint"),
            use && t("db.usesNow", millicores(use.cpu * 1000)),
          ])}
          error={problems.cpuLimit}
          onChange={onChange}
        />
        <ReservedRow values={values} problems={problems} onChange={onChange} />
        {/* The Percona Operator takes node affinity only in place of the rule that keeps the
            members apart. */}
        {database.engine === "mongodb" ? null : (
          <ServersRow
            placed={{ project, resource: databaseAddress(database), name: database.name }}
            chosen={values.servers?.choice}
            onChoose={(servers, choice) =>
              onChange({
                servers: choice && {
                  change: serversChange(servers, database.name, choice),
                  choice,
                },
              })
            }
          />
        )}
      </SettingRows>
    </SettingsGroup>
  )
}

function LimitRow({
  limit,
  value,
  hint,
  error,
  onChange,
}: {
  limit: "cpuLimit" | "memoryLimit"
  value: string
  hint: ReactNode
  error?: string
  onChange: (patch: Partial<Values>) => void
}) {
  const t = useT()
  const { amount } = useQuantityFormat()
  const label = t(`form.${limit}`)
  const unlimited = t("form.unlimited")
  return (
    <SettingRow
      label={label}
      hint={hint}
      error={error}
      value={value ? amount(value, dimensionOf(limit)) : unlimited}
    >
      <AmountInput
        dimension={dimensionOf(limit)}
        aria-label={label}
        aria-invalid={error !== undefined}
        className="w-full sm:w-28"
        value={value}
        placeholder={unlimited}
        onChange={(next) => onChange({ [limit]: next })}
      />
    </SettingRow>
  )
}

const unset = { cpuRequest: "form.cpuUnset", memoryRequest: "form.memoryUnset" } as const

function ReservedRow({
  values,
  problems,
  onChange,
}: {
  values: Values
  problems: Problems
  onChange: (patch: Partial<Values>) => void
}) {
  const t = useT()
  const readOnly = useReadOnly()
  const { amount } = useQuantityFormat()
  const [open, setOpen] = useState(false)
  const { cpuRequest, memoryRequest } = values
  const label = t("form.reserved")
  const parts = [
    cpuRequest && t("form.reservedCpu", amount(cpuRequest, "cpu")),
    memoryRequest && t("form.reservedMemory", amount(memoryRequest, "bytes")),
  ].filter((part) => part !== "")
  const said =
    parts.length > 0 ? t("form.reservedEach", t("common.list", parts)) : t("form.reservedNone")
  const problemOf = (
    typed: Pick<Amounts, "cpuRequest" | "memoryRequest">,
    key: keyof typeof unset,
  ) =>
    isAmount(typed[key], dimensionOf(key))
      ? aboveLimit(
          typed[key],
          values[key === "cpuRequest" ? "cpuLimit" : "memoryLimit"],
          dimensionOf(key),
        )
        ? t("form.requestAboveLimit")
        : undefined
      : t("form.badQuantity")
  return (
    <SettingRow
      label={label}
      hint={readOnly ? undefined : said}
      error={problems.cpuRequest ?? problems.memoryRequest}
      value={said}
    >
      <SettingButton label={`${t("common.edit")} ${label}`} onClick={() => setOpen(true)}>
        {t("common.edit")}
      </SettingButton>
      {open ? (
        <SettingDrawer
          title={label}
          description={t("form.reservedHint")}
          initial={{ cpuRequest, memoryRequest }}
          invalid={(typed) =>
            (["cpuRequest", "memoryRequest"] as const).some((key) => problemOf(typed, key))
          }
          onSave={onChange}
          onClose={() => setOpen(false)}
        >
          {(typed, set) =>
            (["cpuRequest", "memoryRequest"] as const).map((key) => (
              <FormField
                key={key}
                label={t(`form.${key}`)}
                hint={typed[key].trim() === "" ? t(unset[key]) : undefined}
                errors={[problemOf(typed, key)]}
              >
                <AmountInput
                  dimension={dimensionOf(key)}
                  value={typed[key]}
                  placeholder={t("form.notSet")}
                  onChange={(next) => set({ [key]: next })}
                />
              </FormField>
            ))
          }
        </SettingDrawer>
      ) : null}
    </SettingRow>
  )
}

function Commands({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const { describe, shell } = commands(project, database)
  const rows = [
    { label: t("db.command.describe"), command: describe },
    { label: t("db.command.shell"), command: shell },
  ]
  return (
    <section aria-labelledby="db-commands" className="flex flex-col gap-3">
      <SectionHeader id="db-commands" title={t("db.commands")} />
      <ul className="flex flex-col gap-3">
        {rows.map((row) => (
          <li key={row.label} className="flex flex-col gap-1.5">
            <span className="type-meta text-muted-foreground">{row.label}</span>
            <div className="flex flex-wrap items-center gap-x-2 gap-y-1 rounded-lg border bg-muted/40 py-1.5 pr-1.5 pl-3">
              <code className="min-w-48 flex-1 type-mono break-all" translate="no">
                {row.command}
              </code>
              <div className="ml-auto flex items-center">
                <CopyText value={() => row.command} label={t("common.copy")} />
              </div>
            </div>
          </li>
        ))}
      </ul>
    </section>
  )
}
