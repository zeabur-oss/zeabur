import { useQuery } from "@tanstack/react-query"
import { useNavigate, useRouter } from "@tanstack/react-router"

import { nodesQuery } from "@/api/queries/nodes"
import { templatesQuery } from "@/api/queries/create"
import { StoreFields } from "@/components/add/store-fields"
import { TemplateProblem, useTemplateProblem } from "@/components/add/template-problem"
import { useCheck } from "@/components/add/check"
import { CreateForm } from "@/components/add/create-form"
import { useStoreNames } from "@/components/add/taken"
import { SizeDetail } from "@/components/amount-input"
import { useNewConnections } from "@/components/connect"
import { PlaceField } from "@/components/disks/place-field"
import { FormField } from "@/components/form-field"
import { SwitchField } from "@/components/input-field"
import { useDeploy } from "@/components/plan/deploy"
import { StorageClassField, StorageSizeField, useStorage } from "@/components/storage-class"
import { useT, type Translate } from "@/i18n"
import { databaseLink } from "@/lib/place"
import { useQuantityFormat } from "@/lib/quantity"
import { useTyped } from "@/lib/typed"
import { pendingDatabase } from "@/model/connect"
import {
  createDatabase,
  memberOptions,
  nameProblem,
  newDatabase,
  startingResources,
  storageBad,
  versionChoices,
  type NewDatabase,
} from "@/model/database-create"
import { engineLicence, engineName, type Engine } from "@/model/databases"
import { nameFromImage } from "@/model/image-service"
import { databaseClass } from "@/model/disk"
import { chosenClass, lacksClass } from "@/model/storage"
import { Select } from "@zeabur-oss/design-system/components/select"

/** The engine that keeps its own copies, which only matters with more than one instance. */
const replicatingEngine = (form: { members: number; engine: Engine }) =>
  form.members > 1 ? engineName(form.engine) : undefined

/** `servers` is `undefined` until they are read. */
function membersHint(form: NewDatabase, servers: number | undefined, t: Translate) {
  if (form.engine === "mongodb" && (servers ?? 1) > 1 && form.members < 3)
    return t("db.replicaSetHint")
  if (servers === 1 && form.members === 1) return t("db.onOneNode")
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
  const servers = useQuery(nodesQuery).data?.items.length
  const templates = useQuery(templatesQuery).data?.items ?? []
  const storage = useStorage(project)
  const offered = newDatabase(engine, servers ?? 1, templates)
  const [typed, set] = useTyped<NewDatabase>({
    ...offered,
    name: nameFromImage(offered.name, taken),
  })
  const [picked, pickClass] = useTyped<{ name?: string; chosen: boolean }>({ chosen: false })
  const storageClass = picked.chosen ? picked.name : databaseClass(storage, typed.members, servers)
  return {
    form: { ...typed, storage: typed.storage.trim(), storageClass },
    set,
    /** `undefined` for the cluster's default. */
    pickClass: (name: string | undefined) => pickClass({ name, chosen: true }),
    servers,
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
  const taken = useStoreNames(project)
  const database = useNewDatabase(project, engine, taken)
  const { form, set, templates } = database
  const templateProblem = useTemplateProblem(engine, templates)
  const connections = useNewConnections(project, pendingDatabase(form, project))
  const nameIssue = nameProblem(form.name, taken)
  const storageIssue = storageBad(form, templates)
  const noClass = lacksClass(database.storage, form.storageClass)
  const check = useCheck(!!(nameIssue || storageIssue || connections.problem) || noClass)
  const deployment = useDeploy(project, () => void navigate(databaseLink(project, form)))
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
      <TemplateProblem problem={templateProblem} name={engineName(engine)} />
      <VersionAndSize {...database} badSize={check.tried && storageIssue} />
      {form.automaticUpdates === undefined ? null : (
        <SwitchField
          label={t("db.automaticUpdates")}
          description={t("db.automaticUpdatesHint", form.members === 1)}
          checked={form.automaticUpdates}
          onChange={(automaticUpdates) => set({ automaticUpdates })}
        />
      )}
      <PlaceField
        storage={database.storage}
        value={form.storageClass}
        engine={replicatingEngine(form)}
        onChange={database.pickClass}
      />
      <StoreFields
        name={form.name}
        nameError={check.shown(nameIssue, () => t(`db.name.${nameIssue ?? "empty"}`))[0]}
        onName={(name) => set({ name })}
        connections={connections}
        check={check}
        settingsRefused={noClass}
      >
        <MoreFields
          {...database}
          classErrors={check.shown(noClass, () => t("storage.problem.noClass"))}
        />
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
  servers,
  templates,
  storage,
  classErrors,
}: ReturnType<typeof useNewDatabase> & { classErrors: string[] }) {
  const t = useT()
  return (
    <>
      <div className="grid grid-cols-1 gap-5 sm:grid-cols-2">
        <FormField label={t("db.field.members")} hint={membersHint(form, servers, t)}>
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
        onChange={(name) => pickClass(chosenClass(storage, name))}
        errors={classErrors}
      />
    </>
  )
}
