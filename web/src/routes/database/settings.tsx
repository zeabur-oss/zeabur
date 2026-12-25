import { Link } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"

import * as zeabur from "@/api/zeabur"
import { PartNav } from "@/components/part-nav"
import { CopyText } from "@/components/copy-text"
import { AmountInput } from "@/components/amount-input"
import { FormField } from "@/components/form-field"
import { CreatedAt, ObjectYaml } from "@/components/store-detail"
import { GateNote, GateTip, useGate } from "@/components/gate"
import { kindWord, useGrowth } from "@/components/storage-class"
import { useDraftPlanner, usePlanner } from "@/components/plan/planner"
import { serversChange, ServersRow } from "@/components/server-choice"
import { ReadOnlySettings, SettingSwitch } from "@/components/setting-rows"
import { ManagedNote, NameGroup, type Renaming } from "@/components/rename"
import { useT, type Translate } from "@/i18n"
import { claimObjectLink } from "@/lib/place"
import { plainAmount } from "@/lib/quantity"
import { aboveLimit, isAmount } from "@/lib/amount"
import {
  amountsOf,
  commands,
  databaseAddress,
  dragonflyLeastMemory,
  memberChoices,
  engineName,
  shapeForm,
  resourcesOf,
  storageFixed,
  storageProblem,
  type Amounts,
  type Database,
} from "@/model/databases"
import { nameRoot } from "@/model/rename"
import type { ServiceMode } from "@/routes/search"
import { ModeSwitch } from "@/routes/service/views"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"
import { Select } from "@zeabur-oss/design-system/components/select"
import { unreadAsWhole } from "@/lib/status"

const parts = ["compute", "storage"] as const

export const databaseRenaming = (database: Database): Renaming => ({
  name: database.name,
  displayName: database.displayName,
  fallback: database.name,
  tool: database.provenance.tool,
  action: "changeDatabases",
  change: (displayName) => nameRoot(databaseAddress(database), displayName),
})

/** Instances, their CPU and memory, storage and the name; or, in its YAML view, the operator's object
 * and kubectl. A database Zeabur does not create shows only its name and its object's YAML. */
export function DatabaseSettings({
  project,
  database,
  mode,
  onMode,
}: {
  project: string
  database: Database
  mode?: ServiceMode
  onMode: (mode?: ServiceMode) => void
}) {
  const t = useT()
  const renaming = databaseRenaming(database)
  const name = <NameGroup project={project} renaming={renaming} />
  if (database.unmanaged || unreadAsWhole(database.errors))
    return (
      <div className="flex flex-col gap-8">
        <ManagedNote tool={renaming.tool} />
        {name}
        <DatabaseYaml project={project} database={database} />
      </div>
    )
  return (
    <div className="flex flex-col gap-6">
      <ModeSwitch tab="settings" mode={mode} onMode={onMode}>
        {mode ? null : (
          <PartNav label={t("db.settings")} parts={parts} name={(part) => t(`part.${part}`)} />
        )}
      </ModeSwitch>
      {mode === "yaml" ? (
        <div className="flex flex-col gap-8">
          <DatabaseYaml project={project} database={database} />
          <Commands project={project} database={database} />
        </div>
      ) : (
        <>
          <ManagedNote tool={renaming.tool} />
          {database.patchVersion ? (
            <PatchUpdate project={project} database={database} version={database.patchVersion} />
          ) : null}
          {database.automaticUpdates == null ? null : (
            <AutomaticUpdates
              project={project}
              database={database}
              checked={database.automaticUpdates}
            />
          )}
          <Shape key={shapeKey(database)} project={project} database={database} />
          <DatabaseServers project={project} database={database} />
          {name}
          <CreatedAt at={database.createdAt} />
        </>
      )}
    </div>
  )
}

function PatchUpdate({
  project,
  database,
  version,
}: {
  project: string
  database: Database
  version: string
}) {
  const t = useT()
  const planner = useDraftPlanner(project)
  const gate = useGate(project, "changeDatabases")
  const label = t("components.updateTo", version)
  const restarts = t(database.members === 1 ? "db.updateSingle" : "db.updateRolling")
  const review = () =>
    planner.ask(zeabur.planDatabaseUpdate(project, database.engine, database.name, { version }), {
      title: label,
      summary: { lines: [restarts], action: label },
    })
  return (
    <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-v2-border bg-card p-5">
      <div className="flex min-w-0 flex-1 flex-col gap-1 text-sm">
        <p>
          {engineName(database.engine)} {database.version}
        </p>
        <p className="text-muted-foreground">{restarts}</p>
      </div>
      <GateTip gate={gate}>
        <Button size="sm" type="button" onClick={review}>
          {label}
        </Button>
      </GateTip>
      {planner.dialog}
    </div>
  )
}

/** Whether the operator updates the database on its own. */
function AutomaticUpdates({
  project,
  database,
  checked,
}: {
  project: string
  database: Database
  checked: boolean
}) {
  const t = useT()
  const planner = useDraftPlanner(project)
  const gate = useGate(project, "changeDatabases")
  const label = t("db.automaticUpdates")
  const hint = t("db.automaticUpdatesHint", database.members === 1)
  const review = (enabled: boolean) =>
    planner.ask(zeabur.planAutomaticUpdates(project, database.engine, database.name, { enabled }), {
      title: t(enabled ? "draft.turnOn" : "draft.turnOff", label),
      summary: {
        lines: [enabled ? hint : t("db.automaticUpdatesOff")],
        action: t(enabled ? "action.turnOn" : "action.turnOff"),
      },
    })
  return (
    <ReadOnlySettings value={!gate.open}>
      <Card variant="list">
        <SettingSwitch label={label} hint={hint} checked={checked} onChange={review} />
      </Card>
      {planner.dialog}
    </ReadOnlySettings>
  )
}

const AMOUNT_ROWS = [
  ["cpuRequest", "cpuLimit"],
  ["memoryRequest", "memoryLimit"],
] as const satisfies (keyof Amounts)[][]

const AMOUNT_KEYS = AMOUNT_ROWS.flat()

const AMOUNT_LABELS = {
  cpuRequest: "form.cpuRequest",
  cpuLimit: "form.cpuLimit",
  memoryRequest: "form.memoryRequest",
  memoryLimit: "form.memoryLimit",
} as const

/** What is wrong with each typed amount: not a quantity, a request above its limit, or, for
 * Dragonfly, a memory limit below what its threads need. */
function amountProblemsOf(amounts: Amounts, engine: Database["engine"], t: Translate) {
  const problem = (key: keyof Amounts, limit?: keyof Amounts) => {
    const dimension = key.startsWith("cpu") ? "cpu" : "bytes"
    if (!isAmount(amounts[key], dimension)) return "form.badQuantity" as const
    if (limit && aboveLimit(amounts[key], amounts[limit], dimension))
      return "form.requestAboveLimit" as const
    return undefined
  }
  const text = (key: keyof Amounts, limit?: keyof Amounts) => {
    const found = problem(key, limit)
    return found && t(found)
  }
  return {
    cpuRequest: text("cpuRequest", "cpuLimit"),
    cpuLimit: text("cpuLimit"),
    memoryRequest: text("memoryRequest", "memoryLimit"),
    memoryLimit: text("memoryLimit") ?? dragonflyShort(amounts, engine, t),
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

const shapeKey = (d: Database) => `${d.members}/${d.storage}/${JSON.stringify(d.resources)}`

function Shape({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const gate = useGate(project, "changeDatabases")
  const planner = useDraftPlanner(project)
  const asked = amountsOf(database)
  const [members, setMembers] = useState(database.members)
  const [amounts, setAmounts] = useState(asked)
  const [storage, setStorage] = useState(database.storage ?? "")
  const [tried, setTried] = useState(false)
  const problem = storageProblem(database.storage, storage)
  const resized = AMOUNT_KEYS.some((key) => amounts[key].trim() !== asked[key])
  const amountProblems = amountProblemsOf(amounts, database.engine, t)
  const changed =
    members !== database.members || resized || storage.trim() !== (database.storage ?? "")
  const choices = memberChoices[database.engine].includes(database.members)
    ? memberChoices[database.engine]
    : [...memberChoices[database.engine], database.members].sort((a, b) => a - b)
  const disabled = !gate.open
  const { storageClass, fixed, description } = useDatabaseGrowth(project, database)
  const review = () => {
    setTried(true)
    if (problem || Object.values(amountProblems).some(Boolean)) return
    planner.ask(
      zeabur.planDatabaseShape(
        project,
        database.engine,
        database.name,
        shapeForm({ members, resources: resized ? resourcesOf(amounts) : undefined, storage }),
      ),
      { title: t("db.reshape", database.name) },
    )
  }
  const footer = (
    <div className="flex justify-end">
      <GateTip gate={gate}>
        <Button size="sm" type="submit" disabled={!changed}>
          {t("edit.review")}
        </Button>
      </GateTip>
    </div>
  )
  return (
    <form
      className="flex min-w-0 flex-col gap-8"
      onSubmit={(event) => {
        event.preventDefault()
        review()
      }}
    >
      <GateNote gate={gate} />
      <Part id="compute" title={t("part.compute")} description={t("db.computeHint")}>
        <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-2">
          <FormField label={t("db.field.members")}>
            <Select
              size="sm"
              value={String(members)}
              disabled={disabled}
              onValueChange={(value) => setMembers(Number(value))}
              items={choices.map((n) => ({ value: String(n), label: String(n) }))}
            />
          </FormField>
        </div>
        {AMOUNT_ROWS.map((row) => (
          <div key={row[0]} className="grid grid-cols-1 items-start gap-4 sm:grid-cols-2">
            {row.map((key) => (
              <FormField
                key={key}
                label={t(AMOUNT_LABELS[key])}
                errors={tried && amountProblems[key] ? [amountProblems[key]] : []}
              >
                <AmountInput
                  dimension={key.startsWith("cpu") ? "cpu" : "bytes"}
                  value={amounts[key]}
                  placeholder={t("form.notSet")}
                  disabled={disabled}
                  onChange={(value) => setAmounts((a) => ({ ...a, [key]: value }))}
                />
              </FormField>
            ))}
          </div>
        ))}
      </Part>
      <Part id="storage" title={t("part.storage")} description={description}>
        <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-2">
          <FormField
            label={t("db.field.storage")}
            hint={
              storageClass
                ? t("storage.option", kindWord(t, storageClass), storageClass.name, false)
                : undefined
            }
            errors={
              tried && problem
                ? [
                    problem === "shrink"
                      ? t("db.storage.shrink", plainAmount(t, database.storage ?? "", "bytes"))
                      : t("db.storage.invalid"),
                  ]
                : []
            }
          >
            <AmountInput
              dimension="bytes"
              value={storage}
              disabled={disabled || fixed}
              onChange={setStorage}
            />
          </FormField>
        </div>
        <VolumeLink project={project} database={database} />
      </Part>
      {footer}
      {planner.dialog}
    </form>
  )
}

/** The Percona Operator takes node affinity only in place of the rule that keeps the members apart. */
function DatabaseServers({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const gate = useGate(project, "changeDatabases")
  const planner = usePlanner(project)
  if (database.engine === "mongodb") return null
  const { name } = database
  return (
    <ReadOnlySettings value={!gate.open}>
      <Card variant="list" className="empty:hidden">
        <ServersRow
          placed={{ project, resource: databaseAddress(database), name }}
          saveLabel={t("edit.review")}
          onChoose={(servers, choice) =>
            choice &&
            planner.plan({
              title: t("runsOn.of", name),
              changes: [serversChange(servers, name, choice)],
              notes: database.members === 1 ? [t("runsOn.database.single")] : [],
            })
          }
        />
      </Card>
      {planner.dialog}
    </ReadOnlySettings>
  )
}

/** Opens its volume, or the objects of the database when it has several. */
function VolumeLink({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const [claim, ...more] = database.claims
  if (!claim) return null
  const link =
    more.length > 0
      ? {
          to: "/projects/$project/objects" as const,
          params: { project },
          search: { q: database.name },
        }
      : claimObjectLink(project, claim)
  return (
    <Link {...link} className="w-fit text-sm text-secondary hover:text-main hover:underline">
      {t("db.seeVolumes", database.claims.length)}
    </Link>
  )
}

/** Whether the volume can grow, and why not. */
function useDatabaseGrowth(project: string, database: Database) {
  const t = useT()
  const growth = useGrowth(project, database.storageClass)
  if (!storageFixed(database.engine)) return growth
  return {
    storageClass: growth.storageClass,
    fixed: true,
    description: t("db.storage.operatorFixed", engineName(database.engine)),
  }
}

function Part({
  id,
  title,
  description,
  children,
}: {
  id: (typeof parts)[number]
  title: string
  description: string
  children: ReactNode
}) {
  return (
    <section id={id} aria-labelledby={`${id}-title`} className="flex scroll-mt-6 flex-col gap-3">
      <SectionHeader id={`${id}-title`} title={title} description={description} />
      <div className="flex flex-col gap-4 rounded-xl border border-v2-border bg-card p-5">
        {children}
      </div>
    </section>
  )
}

/** The operator's object as YAML, as a service's workload shows in its YAML view. */
function DatabaseYaml({ project, database }: { project: string; database: Database }) {
  return <ObjectYaml project={project} address={databaseAddress(database)} />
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
