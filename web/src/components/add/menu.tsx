import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import PlusIcon from "~icons/ph/plus"

import { reading, type Reading, type Schemas } from "@/api/client"
import { buildsQuery } from "@/api/queries/deployments"
import { capabilitiesQuery, clusterQuery } from "@/api/queries/cluster"
import { creatableQuery } from "@/api/queries/objects"
import { databasesQuery, objectStorageQuery } from "@/api/queries/databases"
import { useOpenAdd } from "@/components/add/open-add"
import { GateTip, useGate, useGates } from "@/components/gate"
import { Problem } from "@/components/problem"
import { UnansweredDatabases } from "@/components/refused"
import { useT, type Translate } from "@/i18n"
import type { AddWhat } from "@/lib/adding"
import { creatable, engineName, engines, unanswered, type Engine } from "@/model/databases"
import { gitNeeds } from "@/model/git-service"
import type { Gate } from "@/components/gate"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { isNotInstalled } from "@/lib/status"

export interface AddChoices {
  /** Opens the form of a choice. */
  open: ReturnType<typeof useOpenAdd>
  image: boolean
  /** Offered engines; `installed` false offers the operator's install steps instead. */
  databases: { engine: Engine; installed: boolean; operator?: Component }[]
  /** Object storage, when the person may create it and whether its operator is installed is
   * known. */
  objectStorage?: { installed: boolean; operator?: Component }
  /** "Deploy from Git": open, or closed by the person's role or by what the cluster lacks. */
  git: {
    open: boolean
    gate: Gate
    install: Component[]
    keelUnavailable: boolean
    registrySetting: boolean
  }
  yaml: boolean
  /** Whether databases and object storage are still read, so either may be offered yet. */
  reading: boolean
  /** Why it is not known whether databases or object storage can be offered. */
  unread?: UnreadChoices
  /** Nothing to offer: the person may only look. */
  none: boolean
  /** Why a service, or a database, cannot be added. */
  gates: { image: Gate; database: Gate }
}

type Component = Schemas.ComponentRef

export interface UnreadChoices {
  error?: Error
  /** The database operators that gave no answer. */
  operators: Schemas.DatabaseOperator[]
}

const known = (error: Schemas.Status | null | undefined) => !error || isNotInstalled(error)

/** Engines whose operator is known to be installed or not. An operator whose databases can't be
 * read is left out. */
function knownEngines(operators: Schemas.DatabaseOperator[] = []) {
  return engines.flatMap((engine) => {
    const operator = creatable(operators).find((o) => o.engine === engine)
    return operator && known(operator.error)
      ? [
          {
            engine,
            installed: !operator.error,
            operator: operator.component ?? undefined,
          },
        ]
      : []
  })
}

const errorIn = (read: Reading<unknown>) => (read.state === "failed" ? read.error : undefined)

/** Object storage, when the role allows it and whether the operator is installed is known. */
function useObjectStorageChoice(project: string | undefined) {
  const gate = useGates(project)("changeObjectStorage")
  const read = reading(useQuery({ ...objectStorageQuery(project ?? ""), enabled: !!project }))
  const choice =
    gate.open && read.state === "known" && known(read.data.error)
      ? { installed: !read.data.error, operator: read.data.component ?? undefined }
      : undefined
  return {
    choice,
    loading: read.state === "loading",
    unread: gate.open ? errorIn(read) : undefined,
  }
}

/** The engines the role allows and whose operator is known. */
function useDatabaseChoices(project: string | undefined) {
  const gate = useGates(project)("changeDatabases")
  const read = reading(useQuery({ ...databasesQuery(project ?? ""), enabled: !!project }))
  return {
    gate,
    choices: gate.open && read.state === "known" ? knownEngines(read.data.operators) : [],
    loading: read.state === "loading",
    unread: gate.open ? errorIn(read) : undefined,
    operators: gate.open && read.state === "known" ? unanswered(read.data) : [],
  }
}

/** "Deploy from Git": open, or closed by the person's role or by what the cluster lacks. */
export function useGitChoice(project: string | undefined): AddChoices["git"] {
  const builds = useQuery({
    ...buildsQuery(project ?? ""),
    enabled: !!project,
    refetchInterval: false,
  })
  // Readable by cluster administrators only; for anyone else whether Keel is there stays unknown.
  const capabilities = useQuery({ ...capabilitiesQuery, retry: false }).data?.items
  const cluster = useQuery(clusterQuery).data
  const gate = useGates(project)("deployFromGit")
  const needs = gitNeeds({
    builds: builds.data,
    capabilities,
    registry: cluster && (cluster.builds.registry ?? ""),
  })
  return gitChoice(gate, needs)
}

function gitChoice(gate: Gate, needs: ReturnType<typeof gitNeeds>): AddChoices["git"] {
  if (!needs)
    return { open: gate.open, gate, install: [], keelUnavailable: false, registrySetting: false }
  return { open: false, gate, ...needs }
}

const unreadChoices = (
  error: Error | undefined,
  operators: UnreadChoices["operators"],
): UnreadChoices | undefined => (error || operators.length > 0 ? { error, operators } : undefined)

/** What the person can deploy in the project: a kind the person's role cannot add is closed, one unknown
 * is offered and the plan's dry run decides. */
export function useAddChoices(project: string | undefined): AddChoices | undefined {
  const creatable = reading(useQuery({ ...creatableQuery(project ?? ""), enabled: !!project }))
  const databases = useDatabaseChoices(project)
  const imageGate = useGate(project, "deploy")
  const store = useObjectStorageChoice(project)
  const git = useGitChoice(project)
  const open = useOpenAdd()
  if (!project || creatable.state === "loading") return undefined
  const yaml = creatable.state === "failed" || creatable.data.items.some((k) => !k.access.denied)
  const unread = unreadChoices(databases.unread ?? store.unread, databases.operators)
  const nothingElse = databases.choices.length === 0 && !store.choice && !unread && !yaml
  return {
    open,
    image: imageGate.open,
    git,
    databases: databases.choices,
    objectStorage: store.choice,
    reading: databases.loading || store.loading,
    unread,
    yaml,
    none: !imageGate.open && nothingElse,
    gates: { image: imageGate, database: databases.gate },
  }
}

/** Why some of the choices are missing. */
export function ChoicesUnread({ unread }: { unread?: UnreadChoices }) {
  if (!unread) return null
  return (
    <>
      {unread.error ? <Problem error={unread.error} /> : null}
      <UnansweredDatabases operators={unread.operators} />
    </>
  )
}

/** One way to deploy, shared by "Create service" and the empty project. */
export interface AddEntry {
  what: AddWhat
  group: "service" | "database" | "storage"
  label: string
  /** The role's verdict; a closed entry shows why. */
  gate: Gate
  /** Set when the cluster lacks something: what, said under the label. */
  why?: string
  /** The component to install first, whose install dialog the entry opens, when Zeabur knows it. */
  install?: Component
}

export const entryTestid = (what: AddWhat) =>
  `add-${what === "objectStorage" ? "object-storage" : what}`

export function gitEntry(git: AddChoices["git"], what: "git" | "upload", t: Translate): AddEntry {
  const entry: AddEntry = { what, group: "service", label: t(`add.${what}`), gate: git.gate }
  if (git.open || !git.gate.open) return entry
  if (git.keelUnavailable) return { ...entry, why: t("add.gitMissing.keel") }
  const note = git.registrySetting ? t("add.gitMissing.registrySetting") : undefined
  if (git.install.length === 0) return { ...entry, why: note ?? "" }
  const names = t(
    "common.list",
    git.install.map((n) => n.name),
  )
  return {
    ...entry,
    why: t("add.installFirst", names),
    install: git.install[0],
  }
}

function operatorEntry(
  what: AddWhat,
  group: AddEntry["group"],
  label: string,
  { installed, operator }: { installed: boolean; operator?: Component },
  t: Translate,
): AddEntry {
  const entry: AddEntry = { what, group, label, gate: { open: true } }
  if (installed || !operator) return entry
  return { ...entry, why: t("add.installFirst", operator.name), install: operator }
}

/** Every way to deploy but the app templates, which are a list of their own. */
export function addEntries(choices: AddChoices, t: Translate): AddEntry[] {
  const { image, database } = choices.gates
  const store = choices.objectStorage
  return [
    gitEntry(choices.git, "git", t),
    gitEntry(choices.git, "upload", t),
    { what: "image", group: "service", label: t("add.image"), gate: image },
    { what: "compose", group: "service", label: t("add.compose"), gate: image },
    ...(database.open
      ? choices.databases.map((d) =>
          operatorEntry(d.engine, "database", engineName(d.engine), d, t),
        )
      : engines.map((engine): AddEntry => ({
          what: engine,
          group: "database",
          label: engineName(engine),
          gate: database,
        }))),
    ...(store ? [operatorEntry("objectStorage", "storage", t("s3.title"), store, t)] : []),
  ]
}

/** Opens the page with every way to deploy. A person who may only look sees why it is closed. */
export function CreateServiceButton({ project }: { project: string }) {
  const t = useT()
  const choices = useAddChoices(project)
  const face = (
    <>
      <PlusIcon aria-hidden="true" data-icon="inline-start" />
      {t("project.entry.create")}
    </>
  )
  if (choices?.none)
    return (
      <GateTip gate={choices.gates.image}>
        <Button size="sm">{face}</Button>
      </GateTip>
    )
  return (
    <Link
      to="/projects/$project/create"
      params={{ project }}
      className={buttonVariants({ size: "sm" })}
    >
      {face}
    </Link>
  )
}
