import { useQuery } from "@tanstack/react-query"
import { useNavigate, useRouter } from "@tanstack/react-router"
import WarningIcon from "~icons/ph/warning"

import type { Schemas } from "@/api/client"
import { capabilitiesQuery, nodesQuery, templatesQuery } from "@/api/queries"
import { StoreFields } from "@/components/add/store-fields"
import { useCheck } from "@/components/add/check"
import { CreateForm } from "@/components/add/create-form"
import { SizeDetail } from "@/components/amount-input"
import { OpenComponentButton } from "@/components/component-installs"
import { useNewConnections } from "@/components/connect"
import { useDatabases } from "@/components/databases"
import { FormField } from "@/components/form-field"
import { SwitchField } from "@/components/input-field"
import { useDeployOf } from "@/components/plan/deploy"
import { StorageClassField, StorageSizeField, useStorage } from "@/components/storage-class"
import { useT, type Translate } from "@/i18n"
import { databaseLink } from "@/lib/place"
import { useQuantityFormat } from "@/lib/quantity"
import { useTyped } from "@/lib/typed"
import type { AppTemplate } from "@/model/app-templates"
import { pendingDatabase } from "@/model/connect"
import {
  createDatabase,
  engineLicence,
  engineName,
  memberOptions,
  missingTemplate,
  nameProblem,
  newDatabase,
  startingResources,
  storageBad,
  unfinishedRequirement,
  versionChoices,
  type Engine,
  type NewDatabase,
} from "@/model/databases"
import { nameFromImage } from "@/model/image-service"
import { chosenClass, databaseClass } from "@/model/storage"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Select } from "@zeabur-oss/design-system/components/select"

/** The engine that keeps its own copies, which only matters with more than one instance. */
const replicatingEngine = (form: { members: number; engine: Engine }) =>
  form.members > 1 ? engineName(form.engine) : undefined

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

function membersHint(form: NewDatabase, nodes: number, t: Translate): string | undefined {
  if (form.engine === "mongodb" && nodes > 1 && form.members < 3) return t("db.replicaSetHint")
  if (nodes <= 1 && form.members === 1) return t("db.onOneNode")
  return undefined
}

/** What to know before it is made: nothing takes over from one replica, and the engine's licence. */
function notesOf({ engine, members }: NewDatabase, t: Translate): string[] {
  const licence = engineLicence[engine]
  return [
    ...(members === 1 ? [t("deploy.oneReplica")] : []),
    ...(licence ? [t("db.licence", engineName(engine), licence)] : []),
  ]
}

/** The form of a new database: what the person picked, over what suits the engine and the cluster. */
function useNewDatabase(project: string, engine: Engine, taken: string[]) {
  const nodes = useQuery(nodesQuery).data?.items.length || 1
  const templates = useQuery(templatesQuery).data?.items ?? []
  const storage = useStorage(project)
  const offered = newDatabase(engine, nodes, templates)
  const [typed, set] = useTyped<NewDatabase>({
    ...offered,
    name: nameFromImage(offered.name, taken),
  })
  const [picked, pickClass] = useTyped<{ name?: string; chosen: boolean }>({ chosen: false })
  const storageClass = picked.chosen ? picked.name : databaseClass(storage, typed.members)
  return {
    form: { ...typed, storage: typed.storage.trim(), storageClass },
    set,
    pickClass: (name: string) => pickClass({ name: chosenClass(storage, name), chosen: true }),
    nodes,
    templates,
    storage,
  }
}

/** A new database of `engine`, with the services that will use it. */
export function DatabaseForm({ project, engine }: { project: string; engine: Engine }) {
  const t = useT()
  const navigate = useNavigate()
  const router = useRouter()
  const { exact } = useQuantityFormat()
  const taken = useDatabases(project).data?.items.map((d) => d.name) ?? []
  const database = useNewDatabase(project, engine, taken)
  const { form, set, templates } = database
  const templateProblem = useTemplateProblem(engine, templates)
  const connections = useNewConnections(project, pendingDatabase(form, project))
  const nameIssue = nameProblem(form.name, taken)
  const storageIssue = storageBad(form, templates)
  const check = useCheck(!!(nameIssue || storageIssue || connections.problem))
  const deployment = useDeployOf(
    project,
    form,
    (made) => void navigate(databaseLink(project, made)),
  )
  const ask = () => ({
    title: t("db.planCreate", form.name),
    changes: [...createDatabase(form, templates), ...connections.changes()],
    notes: connections.notes(),
    view: router.buildLocation(databaseLink(project, form)).href,
  })
  return (
    <CreateForm
      project={project}
      check={check}
      ask={ask}
      deployment={deployment}
      blocked={!!templateProblem}
      action={t("create.button")}
      made={[
        {
          name: form.name,
          detail: t(
            "deploy.databaseOf",
            engineName(engine),
            form.version,
            exact(form.storage, "bytes"),
          ),
        },
      ]}
      notes={notesOf(form, t)}
    >
      <TemplateProblem problem={templateProblem} engine={engine} />
      <VersionAndSize {...database} badSize={check.tried && storageIssue} />
      {form.automaticUpdates === undefined ? null : (
        <SwitchField
          label={t("db.automaticUpdates")}
          description={t("db.automaticUpdatesHint", form.members === 1)}
          checked={form.automaticUpdates}
          onChange={(automaticUpdates) => set({ automaticUpdates })}
        />
      )}
      <StoreFields
        name={form.name}
        nameError={check.shown(nameIssue, () => t(`db.name.${nameIssue ?? "empty"}`))[0]}
        onName={(name) => set({ name })}
        connections={connections}
        check={check}
      >
        <MoreFields {...database} />
      </StoreFields>
    </CreateForm>
  )
}

function VersionAndSize({
  form,
  set,
  templates,
  storage,
  badSize,
}: ReturnType<typeof useNewDatabase> & { badSize: boolean }) {
  const t = useT()
  const { engine } = form
  return (
    <div className="grid grid-cols-1 gap-5 sm:grid-cols-2">
      <FormField label={t("db.field.version")}>
        <Select
          size="sm"
          className="w-full"
          value={form.version}
          onValueChange={(version) => set({ version })}
          translate="no"
          items={versionChoices(engine, templates).map((v) => ({
            value: v,
            label: `${engineName(engine)} ${v}`,
          }))}
        />
      </FormField>
      <StorageSizeField
        label={form.members > 1 ? t("db.field.storage") : t("deploy.size")}
        storage={storage}
        storageClass={form.storageClass}
        value={form.storage}
        bad={badSize}
        onChange={(value) => set({ storage: value })}
      />
    </div>
  )
}

/** How many replicas, what each reserves, and the disks they are on. */
function MoreFields({
  form,
  set,
  pickClass,
  nodes,
  templates,
  storage,
}: ReturnType<typeof useNewDatabase>) {
  const t = useT()
  return (
    <>
      <div className="grid grid-cols-1 gap-5 sm:grid-cols-2">
        <FormField label={t("db.field.members")} hint={membersHint(form, nodes, t)}>
          <Select
            size="sm"
            className="w-full"
            value={String(form.members)}
            onValueChange={(members) => set({ members: Number(members) })}
            items={memberOptions(form.engine, templates).map((n) => ({
              value: String(n),
              label: String(n),
            }))}
          />
        </FormField>
        <FormField label={t("db.field.compute")} hint={t("db.computeLater")}>
          <p className="text-sm">
            <SizeDetail resources={startingResources(form.engine, templates)} />
          </p>
        </FormField>
      </div>
      <StorageClassField
        storage={storage}
        value={form.storageClass}
        engine={replicatingEngine(form)}
        onChange={pickClass}
      />
    </>
  )
}
