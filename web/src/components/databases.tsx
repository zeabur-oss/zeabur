import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import WarningIcon from "~icons/ph/warning"

import type { Schemas } from "@/api/client"
import { databasesQuery, nodesQuery } from "@/api/queries"
import { SizeDetail } from "@/components/amount-input"
import { FormField, NameField } from "@/components/form-field"
import { parseQuantity } from "@/lib/amount"
import { ConnectFields, useNewConnections } from "@/components/connect"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { usePlanStep } from "@/components/plan/planner"
import { StatusPill } from "@/components/status"
import { StorageClassField, StorageSizeField, useStorage } from "@/components/storage-class"
import { useT, type Translate } from "@/i18n"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { engineVersion } from "@/model/database-parts"
import { pendingDatabase } from "@/model/connect"
import { chosenClass, databaseClass } from "@/model/storage"
import {
  createDatabase,
  engineLicence,
  engineName,
  engines,
  memberChoices,
  nameProblem,
  newDatabase,
  creatable,
  presetResources,
  sizePresets,
  dbWord,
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
    .filter((o) => !o.error)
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
  const word = t(dbWord(database.status))
  if (counts)
    return (
      <StatusPill health={database.status.health} size={size}>
        {word}
        <span className="opacity-70">{`${database.ready}/${database.members}`}</span>
      </StatusPill>
    )
  return (
    <StatusPill health={database.status.health} size={size}>
      {database.status.word === "ready" || database.members <= 1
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

/** The form as entered, with the instances and the storage class it suggests until the person
 * picks them. */
function filled(
  entered: NewDatabase,
  picked: { members: boolean; storageClass: boolean },
  nodes: number,
  storage: Schemas.ProjectStorage | undefined,
): NewDatabase {
  const members = picked.members ? entered.members : newDatabase(entered.engine, nodes).members
  const storageClass = picked.storageClass ? entered.storageClass : databaseClass(storage, members)
  return { ...entered, members, storageClass }
}

function membersHint(form: NewDatabase, nodes: number, t: Translate): string | undefined {
  if (form.engine === "mongodb" && nodes > 1 && form.members < 3) return t("db.replicaSetHint")
  if (nodes <= 1 && form.members === 1) return t("db.onOneNode")
  return undefined
}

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
  const [classPicked, setClassPicked] = useState(false)
  const storage = useStorage(project)
  const form = filled(
    entered,
    { members: membersPicked, storageClass: classPicked },
    nodes,
    storage,
  )
  const [tried, setTried] = useState(false)
  const step = usePlanStep(project, onClose)
  const connections = useNewConnections(project, pendingDatabase(form, project))
  const set = (patch: Partial<NewDatabase>) => setForm((f) => ({ ...f, ...patch }))
  const nameIssue = nameProblem(form.name, taken)
  const storageBad = parseQuantity(form.storage) === undefined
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
                setForm({
                  ...newDatabase(engine as Engine, nodes),
                  name: form.name,
                  storageClass: entered.storageClass,
                })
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
          <FormField label={t("db.field.members")} hint={membersHint(form, nodes, t)}>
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
          onChange={(name) => {
            setClassPicked(true)
            set({ storageClass: chosenClass(storage, name) })
          }}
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
