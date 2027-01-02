// Setting a database's backups up, changing them and turning them off.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import { objectQuery, objectsQuery } from "@/api/queries/objects"
import { s3DestinationsQuery } from "@/api/queries/backups"
import * as zeabur from "@/api/zeabur"
import type { Schemas } from "@/api/client"
import { useBackups } from "@/components/backups"
import { DocsLink } from "@/components/docs-link"
import { FormField, NumberInput } from "@/components/form-field"
import { GateTip, useGate } from "@/components/gate"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { type PlanAsk, usePlanStep } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { BackupTimeField, S3Fields } from "@/components/s3-fields"
import { type Translate, useT } from "@/i18n"
import { listItems } from "@/lib/status"
import {
  backupKeys,
  backupNames,
  backupsForm,
  backupsNotes,
  backupsOn,
  backupsSummary,
  currentTarget,
  fixedFolder,
  keepsEverything,
  newBackupTarget,
  ownBackups,
  regionInSecret,
  targetProblems,
  turnOffSummary,
  type BackupTarget,
  type TargetProblem,
} from "@/model/database-backups"
import { type Database } from "@/model/databases"
import { fromDestination } from "@/model/s3-destinations"
import { Button } from "@zeabur-oss/design-system/components/button"

/** Whether the database already has a Secret with keys, and the region in it. */
function useBackupKeys(project: string, database: Database) {
  const name = backupNames(database.name).secret
  const secret = { group: "", version: "v1", resource: "secrets", name }
  const saved = useQuery({ ...objectQuery(project, secret), retry: false }).data
  const secrets = useQuery(objectsQuery(project, { kinds: ["core/secrets"] })).data
  return backupKeys(database, saved?.secretData ?? undefined, secrets)
}

/** The S3 destination the keys were copied from, when they were. */
export function useKeysFrom(project: string, database: Database) {
  const secret = database.backups.store?.secretName ?? backupNames(database.name).secret
  const { data, isPending } = useBackups(project)
  return { from: data?.keysFrom[secret], known: !isPending }
}

/** The settings backups start with: the first S3 destination the person may use, if there is one.
 * `known` is false until the destinations were asked for. */
export function useFirstTarget(database: Database): { target: BackupTarget; known: boolean } {
  const { data: found, isPending } = useQuery(s3DestinationsQuery)
  const first = found?.canUseKeys.denied ? undefined : listItems(found?.destinations)?.[0]
  const folder = fixedFolder(database) ? undefined : database.name
  const target = { ...newBackupTarget(), ...(first ? fromDestination(first, folder) : {}) }
  return { target, known: !isPending }
}

const saveAsk = (
  t: Translate,
  database: Database,
  target: BackupTarget,
  keysExist: boolean,
): Omit<PlanAsk, "changes"> => ({
  title: t(backupsOn(database) ? "db.backup.planEdit" : "db.backup.plan", database.name),
  summary: backupsSummary(t, database, target, keysExist),
  notes: backupsNotes(t, database, target),
})

/** The plan that starts backups to `target`. */
export function useStartBackups(project: string, database: Database, target: BackupTarget) {
  const t = useT()
  const { keysExist } = useBackupKeys(project, database)
  return () => ({
    request: zeabur.planDatabaseBackups(
      project,
      database.engine,
      database.name,
      backupsForm(target, keysExist),
    ),
    plan: saveAsk(t, database, target, keysExist),
  })
}

/** The form's state, and the plans it shows as the drawer's next step. */
function useSettings(project: string, database: Database, onClose: () => void) {
  const t = useT()
  const [target, setTarget] = useState<BackupTarget>(() =>
    ownBackups(database) ? currentTarget(database) : newBackupTarget(),
  )
  const [tried, setTried] = useState(false)
  const [failure, setFailure] = useState<unknown>(undefined)
  const step = usePlanStep(project, onClose)
  const { keysExist, regionSaved } = useBackupKeys(project, database)
  const start = useStartBackups(project, database, target)
  const problems = targetProblems(target, keysExist)
  const ask = (request: Promise<Schemas.Draft>, plan: Omit<PlanAsk, "changes">) => {
    setFailure(undefined)
    void request.then(({ changes }) => step.plan({ ...plan, changes })).catch(setFailure)
  }
  const save = (yaml?: boolean) => {
    setTried(true)
    if (problems.length > 0) return
    const { request, plan } = start()
    ask(request, { ...plan, yaml })
  }
  const turnOff = () =>
    ask(zeabur.planStopDatabaseBackups(project, database.engine, database.name), {
      title: t("db.backup.planOff", database.name),
      summary: turnOffSummary(t, database),
    })
  const set = (patch: Partial<BackupTarget>) => setTarget((v) => ({ ...v, ...patch }))
  const errors = (problem: TargetProblem) =>
    tried && problems.includes(problem) ? [t(`db.backup.problem.${problem}`)] : []
  return { target, set, errors, step, failure, save, turnOff, keysExist, regionSaved }
}

/** The settings of a database's backups, in a drawer. */
export function BackupSettings({
  project,
  database,
  onClose,
}: {
  project: string
  database: Database
  onClose: () => void
}) {
  const t = useT()
  const form = useSettings(project, database, onClose)
  const gate = useGate(project, "changeDatabases")
  const on = backupsOn(database)
  return (
    <PlanDrawer
      step={form.step}
      onClose={onClose}
      title={t("dbBackups.settingsOf", database.name)}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={form.save}
          yaml
          disabled={!gate.open}
          label={t(on ? "db.backup.change" : "db.backup.setUp")}
          note={
            on ? (
              <GateTip gate={gate}>
                <Button variant="ghost" size="sm" onClick={form.turnOff}>
                  {t("db.backup.turnOff")}
                </Button>
              </GateTip>
            ) : null
          }
        />
      }
    >
      <ReviewForm onReview={form.save}>
        <Fields project={project} database={database} form={form} />
        <Limits project={project} database={database} />
        {on ? null : <DocsLink page="cluster/s3-destinations">{t("db.backup.getBucket")}</DocsLink>}
        {form.failure ? <Problem error={form.failure} /> : null}
      </ReviewForm>
    </PlanDrawer>
  )
}

function Fields({
  project,
  database,
  form: { target, set, errors, keysExist, regionSaved },
}: {
  project: string
  database: Database
  form: ReturnType<typeof useSettings>
}) {
  const t = useT()
  const { from } = useKeysFrom(project, database)
  return (
    <>
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <BackupTimeField value={target.time} onChange={(time) => set({ time })} />
      </div>
      {keepsEverything(database) ? null : (
        <FormField label={t("db.backup.keep")} errors={errors("keep")}>
          <NumberInput
            size="sm"
            value={target.keepDays}
            onValue={(keepDays) => set({ keepDays })}
          />
        </FormField>
      )}
      <S3Fields
        target={target}
        set={set}
        errors={errors}
        folder={fixedFolder(database) ? undefined : database.name}
        folderHint={t("db.backup.pathHint")}
        keysHint={
          keysExist ? t("db.backup.keepKeys", backupNames(database.name).secret) : undefined
        }
        regionHint={
          regionSaved && regionInSecret(database.engine) ? t("db.backup.keepRegion") : undefined
        }
        current={ownBackups(database) ? from : undefined}
      />
    </>
  )
}

/** What the engine's operator decides itself. */
function Limits({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const lines = [
    fixedFolder(database) && t("db.backup.fixedFolder", `moco/${project}/${database.name}`),
    keepsEverything(database) && t("db.backup.keepsEverything"),
    database.backupAbilities?.onDemand === false && t("dbBackups.onlyScheduled"),
  ].filter((line) => typeof line === "string")
  return lines.map((line) => (
    <p key={line} className="type-meta text-secondary">
      {line}
    </p>
  ))
}
