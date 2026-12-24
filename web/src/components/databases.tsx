import { useQuery } from "@tanstack/react-query"
import { useNavigate } from "@tanstack/react-router"
import { useState } from "react"
import WarningIcon from "~icons/ph/warning"

import type { Schemas } from "@/api/client"
import { capabilitiesQuery, databasesQuery, nodesQuery, templatesQuery } from "@/api/queries"
import { OpenComponentButton } from "@/components/component-installs"
import { SizeDetail } from "@/components/amount-input"
import { FormField, NameField } from "@/components/form-field"
import { ConnectFields, useNewConnections } from "@/components/connect"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { usePlanStep } from "@/components/plan/planner"
import { StatusPill } from "@/components/status"
import { StorageClassField, StorageSizeField, useStorage } from "@/components/storage-class"
import { useT, type Translate } from "@/i18n"
import { databaseLink } from "@/lib/place"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { engineVersion } from "@/model/database-parts"
import { pendingDatabase } from "@/model/connect"
import { chosenClass, databaseClass } from "@/model/storage"
import type { AppTemplate } from "@/model/app-templates"
import {
  createDatabase,
  engineLicence,
  engineName,
  engines,
  memberOptions,
  nameProblem,
  newDatabase,
  creatable,
  startingResources,
  dbWord,
  missingTemplate,
  storageBad,
  unfinishedRequirement,
  versionChoices,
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

/** `wanted` when it is available, else the first engine available. */
const firstEngine = (wanted: Engine | undefined, available: Engine[]): Engine =>
  wanted && available.includes(wanted)
    ? wanted
    : (engines.find((e) => available.includes(e)) ?? "postgresql")

type TemplateProblem =
  | { kind: "missing" }
  | { kind: "unfinished"; requirement: Schemas.Requirement }
  | undefined

/** Why the engine's template cannot make a database that starts yet. */
function useTemplateProblem(engine: Engine, templates: readonly AppTemplate[]): TemplateProblem {
  const installations = useQuery(capabilitiesQuery).data?.items.flatMap((c) => c.installations)
  if (missingTemplate(engine, templates)) return { kind: "missing" }
  const requirement = unfinishedRequirement(engine, templates, installations)
  return requirement ? { kind: "unfinished", requirement } : undefined
}

function TemplateProblem({ problem, engine }: { problem: TemplateProblem; engine: Engine }) {
  const t = useT()
  if (!problem) return null
  const { component, name } = problem.kind === "unfinished" ? problem.requirement : {}
  return (
    <Alert variant="destructive" role="alert">
      <WarningIcon aria-hidden="true" />
      <AlertDescription>
        {problem.kind === "missing" ? t("db.noTemplate", engineName(engine)) : null}
        {name ? t("db.componentUnfinished", name) : null}
        {component && name ? (
          <>
            {t("common.gap")}
            <OpenComponentButton id={component} className="underline">
              {t("db.openComponent", name)}
            </OpenComponentButton>
          </>
        ) : null}
      </AlertDescription>
    </Alert>
  )
}

type Picked = Partial<Pick<NewDatabase, "members" | "version" | "storage">> & {
  storageClass?: boolean
}

/** The form as entered, with the members, version, disk and storage class it suggests until the
 * person picks them. */
function filled(
  entered: NewDatabase,
  picked: Picked,
  offered: NewDatabase,
  storage: Schemas.ProjectStorage | undefined,
): NewDatabase {
  const members = picked.members ?? offered.members
  const storageClass = picked.storageClass ? entered.storageClass : databaseClass(storage, members)
  return {
    ...entered,
    members,
    version: picked.version ?? offered.version,
    storage: picked.storage ?? offered.storage,
    storageClass,
  }
}

function membersHint(form: NewDatabase, nodes: number, t: Translate): string | undefined {
  if (form.engine === "mongodb" && nodes > 1 && form.members < 3) return t("db.replicaSetHint")
  if (nodes <= 1 && form.members === 1) return t("db.onOneNode")
  return undefined
}

/** The new-database form. */
function useNewDatabase(
  first: Engine,
  nodes: number,
  templates: readonly AppTemplate[],
  storage: Schemas.ProjectStorage | undefined,
) {
  const [entered, setEntered] = useState<NewDatabase>(() => newDatabase(first, nodes))
  const [picked, setPicked] = useState<Picked>({})
  const offered = newDatabase(entered.engine, nodes, templates)
  return {
    form: filled(entered, picked, offered, storage),
    set: (patch: Partial<NewDatabase>) => setEntered((f) => ({ ...f, ...patch })),
    pick: (patch: Picked) => setPicked((p) => ({ ...p, ...patch })),
    switchEngine: (engine: Engine) => {
      setEntered((f) => ({
        ...newDatabase(engine, nodes, templates),
        name: f.name,
        storageClass: f.storageClass,
      }))
      setPicked((p) => ({ storageClass: p.storageClass }))
    },
  }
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
  const navigate = useNavigate()
  const nodeList = useQuery(nodesQuery).data?.items ?? []
  const nodes = nodeList.length || 1
  const first = firstEngine(engine, available)
  const templates = useQuery(templatesQuery).data?.items ?? []
  const storage = useStorage(project)
  const { form, set, pick, switchEngine } = useNewDatabase(first, nodes, templates, storage)
  const templateProblem = useTemplateProblem(form.engine, templates)
  const [tried, setTried] = useState(false)
  const step = usePlanStep(project, onClose, () => {
    void navigate(databaseLink(project, form))
  })
  const connections = useNewConnections(project, pendingDatabase(form, project))
  const nameIssue = nameProblem(form.name, taken)
  const storageIssue = storageBad(form, templates)
  const resources = startingResources(form.engine, templates)
  const review = () => {
    setTried(true)
    if (nameIssue || storageIssue || templateProblem || connections.problem) return
    step.plan({
      title: t("db.planCreate", form.name),
      changes: [
        ...createDatabase({ ...form, storage: form.storage.trim() }, templates),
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
                switchEngine(engine as Engine)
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
              onValueChange={(version) => {
                pick({ version })
              }}
              translate="no"
              items={versionChoices(form.engine, templates).map((v) => ({
                value: v,
                label: `${engineName(form.engine)} ${v}`,
              }))}
            />
          </FormField>
          <FormField label={t("db.field.members")} hint={membersHint(form, nodes, t)}>
            <Select
              size="sm"
              value={String(form.members)}
              onValueChange={(members) => {
                pick({ members: Number(members) })
              }}
              items={memberOptions(form.engine, templates).map((n) => ({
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
            bad={tried && storageIssue}
            onChange={(value) => pick({ storage: value })}
          />
          <FormField label={t("db.field.compute")} hint={t("db.computeLater")}>
            <p className="text-sm">
              <SizeDetail resources={resources} />
            </p>
          </FormField>
        </div>
        <StorageClassField
          storage={storage}
          value={form.storageClass}
          engine={replicatingEngine(form)}
          onChange={(name) => {
            pick({ storageClass: true })
            set({ storageClass: chosenClass(storage, name) })
          }}
        />
        <Licence engine={form.engine} />
        <TemplateProblem problem={templateProblem} engine={form.engine} />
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
