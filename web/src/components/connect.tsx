import { reading, type Reading, type Schemas } from "@/api/client"
import { useQuery } from "@tanstack/react-query"
import { useId, useState } from "react"

import { databasesQuery } from "@/api/queries/databases"
import { projectQuery } from "@/api/queries/projects"
import { FormField, TrimmedInput } from "@/components/form-field"
import { LoadingRows } from "@/components/page"
import { PlanDrawer, ReviewFooter } from "@/components/plan/plan-drawer"
import { usePlanStep, type PlanAsk } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { UnansweredDatabases } from "@/components/refused"
import { useT, type Translate } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import {
  candidates,
  connectChanges,
  connected,
  connectionImports,
  nameProblem,
  namesOf,
  pgExtras,
  suggestedName,
  variablesFor,
  type Connectable,
  type NameProblem,
} from "@/model/connect"
import { engineName, unanswered, type DatabaseSummary } from "@/model/databases"
import type { Service } from "@/model/service"
import { storeTitle } from "@/model/rename"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Label } from "@zeabur-oss/design-system/components/label"
import { Select } from "@zeabur-oss/design-system/components/select"

interface Choice {
  /** `kind/name` of each service picked. */
  picked: string[]
  /** As typed; the suggested name until then. */
  name?: string
  extras: boolean
  /** The S3 bucket; the store's first until chosen. */
  bucket?: string
}

const keyOf = (s: { kind: string; name: string }) => `${s.kind}/${s.name}`

/** Databases of two engines can have one name. */
const storeKey = ({ engine, name }: Pick<Connectable, "engine" | "name">) => `${engine}/${name}`

/** Its title, with the engine when another of `all` has the same one. */
const labelIn = (all: DatabaseSummary[], database: DatabaseSummary) => {
  const title = storeTitle(database)
  return all.some((d) => d !== database && storeTitle(d) === title)
    ? `${title} (${engineName(database.engine)})`
    : title
}

const bucketOf = (database: Connectable, choice: Choice) => choice.bucket ?? database.buckets?.[0]

const newChoice = (picked: string[] = []): Choice => ({ picked, extras: false })

/** The name the connection uses in these services, and what is wrong with it. */
function namingOf(database: Connectable, targets: Service[], choice: Choice) {
  const fresh = pickedOf(targets, choice).filter((s) => !connected(s, database))
  const name = choice.name ?? suggestedName(database, fresh, choice.extras)
  return { fresh, name, problem: nameProblem(database, fresh, name, choice.extras) }
}

const nameProblemText = (t: Translate, problem: NameProblem) =>
  problem.kind === "invalid"
    ? t("connect.badName")
    : t("connect.taken", problem.name, problem.service)

/** Services the person may change, for connecting a database. */
export function useTargets(project: string): Service[] {
  return candidates(useQuery(projectQuery(project)).data?.services ?? [])
}

const pickedOf = (targets: Service[], choice: Choice) =>
  targets.filter((s) => choice.picked.includes(keyOf(s)))

/** The plan of connecting; `pending` when the database is created in the same plan. */
function connectAsk(
  t: Translate,
  database: Connectable,
  targets: Service[],
  choice: Choice,
): PlanAsk {
  const names = t(
    "common.list",
    targets.map((s) => s.name),
  )
  return {
    title: t("connect.planTitle", database.name, names),
    changes: connectChanges(database, targets, {
      ...choice,
      name: choice.name ?? suggestedName(database, targets, choice.extras),
      bucket: bucketOf(database, choice),
    }),
  }
}

/** The services to connect, and the variables each gets. */
function connectNote(t: Translate, database: Connectable, name: string, extras: boolean) {
  const secret = database.app?.secretName ?? ""
  if (database.engine === "postgresql") return t("connect.note.postgresql", secret)
  if (database.engine === "s3") return t("connect.note.s3", secret)
  return t("connect.note.url", secret, name, namesOf(database, name, extras).password ?? "")
}

/** The engine's own option: the S3 bucket, or PostgreSQL's extra variables. */
function EngineOption({
  database,
  choice,
  onChange,
}: {
  database: Connectable
  choice: Choice
  onChange: (choice: Choice) => void
}) {
  const t = useT()
  const id = useId()
  if (database.engine === "s3" && database.buckets?.length)
    return (
      <FormField label={t("connect.bucket")}>
        <Select
          size="sm"
          value={bucketOf(database, choice) ?? ""}
          translate="no"
          onValueChange={(bucket) => onChange({ ...choice, bucket })}
          items={database.buckets.map((b) => ({ value: b, label: b }))}
        />
      </FormField>
    )
  if (database.engine !== "postgresql") return null
  return (
    <div className="flex items-start gap-2.5">
      <Checkbox
        id={`${id}-extras`}
        checked={choice.extras}
        onCheckedChange={(extras) => onChange({ ...choice, extras })}
        className="mt-0.5"
      />
      <Label htmlFor={`${id}-extras`}>{t("connect.extras", t("common.list", pgExtras))}</Label>
    </div>
  )
}

function ConnectFields({
  database,
  targets,
  choice,
  onChange,
  fixed = false,
  tried = false,
}: {
  database: Connectable
  targets: Service[]
  choice: Choice
  onChange: (choice: Choice) => void
  /** The caller chose the service: no list. */
  fixed?: boolean
  tried?: boolean
}) {
  const t = useT()
  const id = useId()
  return (
    <div className="flex flex-col gap-4">
      {fixed ? null : (
        <div className="flex flex-col gap-1.5">
          <span className="w-fit type-body font-medium text-main" id={`${id}-services`}>
            {t("connect.services")}
          </span>
          {targets.length === 0 ? (
            <p className="type-meta text-muted-foreground">{t("connect.noTargets")}</p>
          ) : (
            <ul
              aria-labelledby={`${id}-services`}
              className="max-h-56 divide-y divide-main overflow-y-auto rounded-lg border border-main"
            >
              {targets.map((s) => {
                const key = keyOf(s)
                const already = connected(s, database)
                return (
                  <li key={key} className="flex h-10 min-w-0 items-center gap-2.5 px-3">
                    <Checkbox
                      id={`${id}-${key}`}
                      checked={already || choice.picked.includes(key)}
                      disabled={already}
                      onCheckedChange={(on) => onChange(toggled(choice, key, on))}
                    />
                    <Label htmlFor={`${id}-${key}`} className="min-w-0 flex-1">
                      <span className="truncate type-mono" translate="no">
                        {s.name}
                      </span>
                    </Label>
                    {already ? (
                      <span className="type-meta text-muted-foreground">
                        {t("connect.already")}
                      </span>
                    ) : null}
                  </li>
                )
              })}
            </ul>
          )}
        </div>
      )}
      <ConnectionVariables
        database={database}
        targets={targets}
        choice={choice}
        onChange={onChange}
        named={!fixed}
        showImports
        tried={tried}
      />
    </div>
  )
}

interface ConnectionProps {
  database: Connectable
  targets: Service[]
  choice: Choice
  onChange: (choice: Choice) => void
}

const toggled = (choice: Choice, key: string, on: boolean): Choice => ({
  ...choice,
  picked: on ? [...choice.picked, key] : choice.picked.filter((k) => k !== key),
})

function ImportNotes({ database, targets, choice }: Omit<ConnectionProps, "onChange">) {
  const t = useT()
  const notes = targets.flatMap((target) => {
    const { names, unknown } = connectionImports(target)
    const overrides = variablesFor(database, target, choice).flatMap(({ name }) => {
      const source = names.get(name)
      return source
        ? [t("connect.override", target.name, name, kindName(t, source.kind), source.name ?? "")]
        : []
    })
    return [
      ...overrides,
      ...unknown.map((source) =>
        t("connect.unknown", target.name, kindName(t, source.kind), source.name ?? ""),
      ),
    ]
  })
  return [...new Set(notes)].map((note) => (
    <p key={note} className="type-meta text-secondary">
      {note}
    </p>
  ))
}

/** The variables the picked services get; nothing while none is picked. */
export function ConnectionVariables({
  database,
  targets,
  choice,
  onChange,
  named = true,
  showImports = false,
  tried,
}: ConnectionProps & {
  /** Name the service even when it is the only one. */
  named?: boolean
  showImports?: boolean
  tried: boolean
}) {
  const t = useT()
  const { fresh: picked, name, problem } = namingOf(database, targets, choice)
  const full = { ...choice, name, bucket: bucketOf(database, choice) }
  if (picked.length === 0) return null
  return (
    <>
      <FormField
        label={t("connect.variable")}
        errors={
          (tried || choice.name !== undefined) && problem ? [nameProblemText(t, problem)] : []
        }
      >
        <TrimmedInput
          size="sm"
          mono
          value={name}
          autoComplete="off"
          spellCheck={false}
          onValue={(name) => onChange({ ...choice, name })}
        />
      </FormField>
      {showImports ? <ImportNotes database={database} targets={picked} choice={full} /> : null}
      <EngineOption database={database} choice={choice} onChange={onChange} />
      <div className="flex flex-col gap-1.5">
        <span className="w-fit type-body font-medium text-main">{t("connect.adds")}</span>
        <ul className="flex flex-col">
          {picked.map((s) => (
            <li
              key={keyOf(s)}
              className="flex flex-col gap-x-4 gap-y-0.5 border-t border-rule py-2 sm:flex-row"
            >
              {picked.length > 1 || named ? (
                <span className="shrink-0 type-meta text-muted-foreground sm:w-32" translate="no">
                  {s.name}
                </span>
              ) : null}
              <span className="min-w-0 type-mono wrap-anywhere" translate="no">
                {variablesFor(database, s, full)
                  .map((e) => e.name)
                  .join(", ")}
              </span>
            </li>
          ))}
        </ul>
        <p className="type-meta text-muted-foreground">
          {connectNote(t, database, name, choice.extras)}
        </p>
      </div>
    </>
  )
}

/** The services that will use a database or store the form creates, picked in a row. */
export function UsedBy({
  database,
  targets,
  choice,
  onChange,
  unread,
}: ConnectionProps & {
  /** The services could not be read, so there may be some to pick. */
  unread: boolean
}) {
  const t = useT()
  const id = useId()
  const { fresh: picked, name } = namingOf(database, targets, choice)
  const names = t(
    "common.list",
    picked.map((s) => s.name),
  )
  return (
    <fieldset className="flex min-w-0 flex-col gap-2">
      <legend className="mb-2 type-body font-medium text-main">{t("connect.usedBy")}</legend>
      {targets.length > 0 ? (
        <div className="flex max-h-56 flex-wrap gap-x-5 gap-y-2 overflow-y-auto">
          {targets.map((s) => {
            const key = keyOf(s)
            return (
              <span key={key} className="flex min-w-0 items-center gap-2">
                <Checkbox
                  id={`${id}-${key}`}
                  checked={choice.picked.includes(key)}
                  onCheckedChange={(on) => onChange(toggled(choice, key, on))}
                />
                <label
                  htmlFor={`${id}-${key}`}
                  translate="no"
                  className="min-w-0 type-body text-main"
                >
                  {s.name}
                </label>
              </span>
            )
          })}
        </div>
      ) : null}
      <p className="type-meta text-secondary">
        {targets.length === 0
          ? t(unread ? "clusterUsage.servicesUnreadable" : "connect.noTargets")
          : picked.length > 0
            ? t("connect.usedByPicked", names, name)
            : t("connect.usedByHint")}
      </p>
      <ImportNotes
        database={database}
        targets={picked}
        choice={{ ...choice, name, bucket: bucketOf(database, choice) }}
      />
    </fieldset>
  )
}

/** The databases a service can be connected to, and those without a user for it. */
function useChoosable(project: string, enabled: boolean) {
  const read = reading(useQuery({ ...databasesQuery(project), enabled }))
  const all = read.state === "known" ? read.data.items : []
  return { read, usable: all.filter((d) => d.app), unusable: all.filter((d) => !d.app) }
}

/** The database to connect, or why there is none to choose. */
function DatabaseField({
  read,
  usable,
  unusable,
  database,
  onChoose,
}: {
  read: Reading<Schemas.DatabaseList>
  usable: DatabaseSummary[]
  unusable: DatabaseSummary[]
  database?: Connectable
  onChoose: (database: DatabaseSummary) => void
}) {
  const t = useT()
  if (read.state === "loading") return <LoadingRows label={t("common.loading")} rows={2} />
  if (read.state === "failed") return <Problem error={read.error} />
  const missing = unanswered(read.data)
  return (
    <>
      <UnansweredDatabases operators={missing} line />
      {usable.length === 0 ? (
        missing.length > 0 ? null : (
          <p className="type-meta text-muted-foreground">{t("connect.noDatabases")}</p>
        )
      ) : (
        <FormField label={t("connect.database")}>
          <Select
            size="sm"
            value={database ? storeKey(database) : ""}
            translate="no"
            onValueChange={(key) => {
              const next = usable.find((d) => storeKey(d) === key)
              if (next) onChoose(next)
            }}
            items={usable.map((d) => ({ value: storeKey(d), label: labelIn(usable, d) }))}
          />
        </FormField>
      )}
      {unusable.map((d) => (
        <p key={storeKey(d)} className="type-meta text-muted-foreground">
          {t("connect.noApp", d.name)}
        </p>
      ))}
    </>
  )
}

function AlreadyConnected({ service, database }: { service?: Service; database: Connectable }) {
  const t = useT()
  return service && connected(service, database) ? (
    <p className="type-meta text-muted-foreground">{t("connect.readBy", database.name)}</p>
  ) : null
}

/** "Connect to a service" from a database, or "Add a database connection" from a service. */
export function ConnectDrawer({
  project,
  database: fixedDatabase,
  service,
  onClose,
}: {
  project: string
  database?: Connectable
  service?: Service
  onClose: () => void
}) {
  const t = useT()
  const choosable = useChoosable(project, !fixedDatabase)
  const [chosen, setChosen] = useState<string>()
  const database =
    fixedDatabase ?? choosable.usable.find((d) => storeKey(d) === chosen) ?? choosable.usable[0]
  const everyone = useTargets(project)
  const targets = service ? [service] : everyone
  const [choice, setChoice] = useState<Choice>(() => newChoice(service ? [keyOf(service)] : []))
  const [tried, setTried] = useState(false)
  const step = usePlanStep(project, onClose)
  const naming = database && namingOf(database, targets, choice)
  const none = !naming?.fresh.length
  const review = (yaml?: boolean) => {
    setTried(true)
    if (none || naming.problem) return
    step.plan({ ...connectAsk(t, database, naming.fresh, { ...choice, name: naming.name }), yaml })
  }
  const title = service
    ? t("connect.titleService", service.name)
    : t("connect.title", database?.name ?? "")
  return (
    <PlanDrawer
      step={step}
      onClose={onClose}
      title={title}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={review}
          yaml
          disabled={none}
          label={t("action.connectGit")}
        />
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault()
          review()
        }}
      >
        {fixedDatabase ? null : (
          <DatabaseField
            {...choosable}
            database={database}
            onChoose={(next) => {
              setChosen(storeKey(next))
              setChoice((c) => ({ ...c, name: undefined, extras: false }))
            }}
          />
        )}
        {database ? (
          <>
            <AlreadyConnected service={service} database={database} />
            <ConnectFields
              database={database}
              targets={targets}
              choice={choice}
              onChange={setChoice}
              fixed={!!service}
              tried={tried}
            />
          </>
        ) : null}
      </form>
    </PlanDrawer>
  )
}

/** The services a create form connects to what it creates, and the plan's part for them. */
export function useNewConnections(project: string, pending: Connectable) {
  const t = useT()
  const targets = useTargets(project)
  const unread = reading(useQuery(projectQuery(project))).state === "failed"
  const [choice, setChoice] = useState<Choice>(() => newChoice())
  const { fresh: picked, name, problem } = namingOf(pending, targets, choice)
  return {
    fieldProps: { database: pending, targets, unread, choice, onChange: setChoice },
    problem: picked.length > 0 ? problem : undefined,
    any: picked.length > 0,
    changes: () =>
      connectChanges(pending, picked, { ...choice, name, bucket: bucketOf(pending, choice) }),
    notes: () =>
      picked.length > 0
        ? [
            t(
              "connect.waitsReady",
              t(
                "common.list",
                picked.map((s) => s.name),
              ),
              pending.name,
            ),
          ]
        : undefined,
  }
}
