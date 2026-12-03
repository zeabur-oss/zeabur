import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState } from "react"
import WarningIcon from "~icons/ph/warning"

import type { Schemas } from "@/api/client"
import { databasesQuery, nodesQuery } from "@/api/queries"
import { Ago } from "@/components/bits"
import { SizeDetail } from "@/components/amount-input"
import { FormField, NameField, quantity } from "@/components/form-field"
import { ConnectFields, useNewConnections } from "@/components/connect"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { usePlanStep } from "@/components/plan/planner"
import { StatusPill } from "@/components/status"
import { StorageClassField, StorageSizeField, useStorage } from "@/components/storage-class"
import { useGate } from "@/components/gate"
import { OpenButton } from "@/components/store-detail"
import { useT } from "@/i18n"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { databaseLink } from "@/lib/place"
import { engineVersion } from "@/model/database-parts"
import { pendingDatabase } from "@/model/connect"
import { chosenClass } from "@/model/storage"
import {
  createDatabase,
  engineLicence,
  engineName,
  engines,
  backupUnreadable,
  lastRun,
  memberChoices,
  nameProblem,
  newDatabase,
  creatable,
  operatorName,
  presetResources,
  sizePresets,
  stateHealth,
  versions,
  type Database,
  type Engine,
  type NewDatabase,
} from "@/model/databases"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Select } from "@zeabur-oss/design-system/components/select"

export const useDatabases = (project: string) => useQuery(databasesQuery(project))

/** Engines whose operator is installed and readable, and which Zeabur creates databases of. */
export const installedEngines = (data: Schemas.ProjectDatabases) =>
  creatable(data.operators)
    .filter((o) => o.state === "installed")
    .map((o) => o.engine)

export function DatabaseState({
  database,
  size = "sm",
  counts = false,
}: {
  database: Database
  size?: "sm" | "md"
  /** The ready count after the word, as a service's header shows it. */
  counts?: boolean
}) {
  const t = useT()
  const word = t(`db.state.${database.state}`)
  if (counts)
    return (
      <StatusPill health={stateHealth[database.state]} size={size}>
        {word}
        <span className="opacity-70">{`${database.ready}/${database.members}`}</span>
      </StatusPill>
    )
  return (
    <StatusPill health={stateHealth[database.state]} size={size}>
      {database.state === "ready" || database.members <= 1
        ? word
        : `${word}${t("common.sep")}${t("db.membersReady", database.ready, database.members)}`}
    </StatusPill>
  )
}

/** `MongoDB 7.0`, with the image's own tag (`7.0.43-23`) on hover. */
export function EngineVersion({ database }: { database: Database }) {
  const label = engineVersion(database)
  if (!database.version || label.endsWith(` ${database.version}`)) return <>{label}</>
  return (
    <Tooltip content={<span className="type-mono">{database.version}</span>}>
      <span>{label}</span>
    </Tooltip>
  )
}

export function DatabaseRow({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const run = lastRun(database)
  return (
    <li className="flex items-center gap-2.5 border-t border-rule py-2.75">
      <div className="flex min-w-0 flex-1 flex-col">
        <Link
          {...databaseLink(project, database)}
          className="truncate type-mono hover:underline"
          translate="no"
        >
          {database.name}
        </Link>
        <span className="truncate type-meta text-muted-foreground">
          <EngineVersion database={database} />
          {t("common.sep")}
          {backupUnreadable(database) ? (
            t("db.backup.unreadable")
          ) : run ? (
            <>
              {t("db.backup.last")} <Ago iso={run.finishedAt ?? run.startedAt} />
            </>
          ) : database.backups.schedules.length > 0 ? (
            t("db.backup.noRun")
          ) : (
            t("db.backup.none")
          )}
        </span>
      </div>
      <DatabaseState database={database} />
    </li>
  )
}

/** What keeps databases from being listed or created: no operator, or no right to read one. */
export function OperatorNotes({ data }: { data: Schemas.ProjectDatabases }) {
  const t = useT()
  const installed = installedEngines(data)
  const refused = data.operators.filter((o) => o.state === "refused")
  return (
    <>
      {installed.length === 0 && refused.length === 0 ? (
        <p className="border-t border-rule py-2.5 type-meta text-muted-foreground">
          {t("db.noOperator")}
          {t("common.gap")}
          <Link to="/cluster/components" className="text-foreground hover:underline">
            {t("backups.seeComponents")}
          </Link>
        </p>
      ) : null}
      {refused.map((o) => (
        <p key={o.module} className="border-t border-rule py-2.5 type-meta text-muted-foreground">
          {t("db.refused", operatorName(o))}
        </p>
      ))}
    </>
  )
}

/** "New database", and its form, when an operator is installed. */
export function NewDatabaseButton({
  project,
  data,
  size = "xs",
}: {
  project: string
  data: Schemas.ProjectDatabases
  size?: "xs" | "sm"
}) {
  const t = useT()
  const gate = useGate(project, "changeDatabases")
  const available = installedEngines(data)
  if (available.length === 0) return null
  return (
    <OpenButton
      gate={gate}
      label={t("db.new")}
      size={size}
      form={(close) => (
        <NewDatabaseDrawer
          project={project}
          engines={available}
          taken={data.items.map((d) => d.name)}
          onClose={close}
        />
      )}
    />
  )
}

/** The licence of an engine whose terms limit how it may be offered. */
function Licence({ engine }: { engine: Engine }) {
  const t = useT()
  const licence = engineLicence[engine]
  if (!licence) return null
  return (
    <p className="type-meta text-muted-foreground">
      {t("db.licence", engineName(engine), licence)}
    </p>
  )
}

/** The engine that keeps its own copies, which only matters with more than one instance. */
const replicatingEngine = (form: { members: number; engine: Engine }) =>
  form.members > 1 ? engineName(form.engine) : undefined

export function NewDatabaseDrawer({
  project,
  engines: available,
  engine,
  taken,
  onClose,
}: {
  project: string
  engines: Engine[]
  /** The engine to start with, when offered. */
  engine?: Engine
  taken: string[]
  onClose: () => void
}) {
  const t = useT()
  const nodeList = useQuery(nodesQuery).data?.items ?? []
  const nodes = nodeList.length || 1
  const first =
    engine && available.includes(engine)
      ? engine
      : (engines.find((e) => available.includes(e)) ?? "postgresql")
  const [entered, setForm] = useState<NewDatabase>(() => newDatabase(first, nodes))
  const [membersPicked, setMembersPicked] = useState(false)
  const form = {
    ...entered,
    members: membersPicked ? entered.members : newDatabase(entered.engine, nodes).members,
  }
  const [tried, setTried] = useState(false)
  const step = usePlanStep(project, onClose)
  const storage = useStorage(project)
  const connections = useNewConnections(project, pendingDatabase(form, project))
  const set = (patch: Partial<NewDatabase>) => setForm((f) => ({ ...f, ...patch }))
  const nameIssue = nameProblem(form.name, taken)
  const storageBad = !quantity.test(form.storage.trim())
  const resources = presetResources[form.engine][form.size]
  const review = () => {
    setTried(true)
    if (nameIssue || storageBad || connections.problem) return
    step.plan({
      title: t("db.planCreate", form.name),
      changes: [
        ...createDatabase({ ...form, storage: form.storage.trim() }),
        ...connections.changes(),
      ],
      notes: connections.notes(),
    })
  }
  return (
    <PlanDrawer
      step={step}
      onClose={onClose}
      title={t("db.new")}
      description={t("db.newBody")}
      footer={<ReviewFooter onCancel={onClose} onReview={review} />}
    >
      <ReviewForm onReview={review}>
        {available.length > 1 ? (
          <FormField label={t("db.field.engine")}>
            <Select
              size="sm"
              value={form.engine}
              onValueChange={(engine) => {
                setForm({ ...newDatabase(engine as Engine, nodes), name: form.name })
                setMembersPicked(false)
                connections.reset()
              }}
              items={available.map((e) => ({ value: e, label: t(`db.engine.${e}`) }))}
            />
          </FormField>
        ) : null}
        <NameField
          label={t("db.field.name")}
          error={tried && nameIssue ? t(`db.name.${nameIssue}`) : undefined}
          value={form.name}
          onChange={(name) => set({ name })}
        />
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <FormField label={t("db.field.version")}>
            <Select
              size="sm"
              value={form.version}
              onValueChange={(version) => set({ version })}
              translate="no"
              items={versions[form.engine].map((v) => ({
                value: v.label,
                label: `${engineName(form.engine)} ${v.label}`,
              }))}
            />
          </FormField>
          <FormField
            label={t("db.field.members")}
            hint={
              form.engine === "mongodb" && nodes > 1 && form.members < 3
                ? t("db.replicaSetHint")
                : nodes <= 1 && form.members === 1
                  ? t("db.onOneNode")
                  : undefined
            }
          >
            <Select
              size="sm"
              value={String(form.members)}
              onValueChange={(members) => {
                setMembersPicked(true)
                set({ members: Number(members) })
              }}
              items={memberChoices[form.engine].map((n) => ({
                value: String(n),
                label: String(n),
              }))}
            />
          </FormField>
          <StorageSizeField
            label={t("db.field.storage")}
            storage={storage}
            storageClass={form.storageClass}
            value={form.storage}
            bad={tried && storageBad}
            onChange={(value) => set({ storage: value })}
          />
          <FormField label={t("db.field.size")} hint={<SizeDetail resources={resources} />}>
            <Select
              size="sm"
              value={form.size}
              onValueChange={(size) => set({ size: size as NewDatabase["size"] })}
              items={sizePresets.map((p) => ({ value: p, label: t(`db.size.${p}`) }))}
            />
          </FormField>
        </div>
        <StorageClassField
          storage={storage}
          value={form.storageClass}
          engine={replicatingEngine(form)}
          onChange={(name) => set({ storageClass: chosenClass(storage, name) })}
        />
        <Licence engine={form.engine} />
        {form.members === 1 ? (
          <Alert variant="warn" role="note">
            <WarningIcon aria-hidden="true" />
            <AlertDescription>{t("db.noRedundancy", false)}</AlertDescription>
          </Alert>
        ) : null}
        <ConnectFields {...connections.fieldProps} optional tried={tried} />
      </ReviewForm>
    </PlanDrawer>
  )
}
