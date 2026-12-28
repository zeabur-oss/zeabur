// The components page: which components are installed, the state of each, and the order.
import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import type { Install } from "@/model/installs"
import { needOf, updateOf } from "@/model/component-state"
import type { Health } from "@/model/service"

type Progress = Pick<Schemas.ComponentProgress, "action" | "verdict"> & Pick<Install, "change">

export function progressTitle(
  t: Translate,
  { action, verdict, change }: Progress,
  name: string,
  installation?: Schemas.Installation,
) {
  const verb = action === "remove" ? action : (change ?? changeOf(installation))
  switch (verdict) {
    case "needsInput":
    case "needsReview":
      return t(`components.verdict.${verdict}`)
    case "waiting":
      return verb === "remove" ? t("components.remove.waiting") : t("components.waitsFor", name)
    case "running":
    case "failed":
    case "failedAndTryingAgain": {
      const word = actionWord(t, { action, verdict }, verb)
      return verdict === "failedAndTryingAgain" ? t("components.tryingAgain", word) : word
    }
    case "resultUnknown":
      return t(`components.${verb ?? "install"}.resultUnknown`)
    case "done":
      return verb ? t(`components.${verb}.done`) : t("components.word.installed")
  }
}

function actionWord(
  t: Translate,
  { action, verdict }: Progress,
  verb: ReturnType<typeof changeOf> | "remove",
) {
  if (verb === "remove" || !verb) return t(`components.word.${progressWord({ action, verdict })}`)
  return t(`components.${verb}.${verdict === "running" ? "running" : "failed"}`)
}

function changeOf(installation?: Schemas.Installation) {
  if (!installation || installation.unstarted?.length) return undefined
  if (updateOf(installation)) return "update"
  if (installation.outdated) return "applyChanges"
  return installation.version ? "change" : undefined
}

export type Job = Progress | "unread"

export const progressHealth = {
  running: "progress",
  waiting: "progress",
  failed: "fail",
  failedAndTryingAgain: "fail",
  needsInput: "warn",
  needsReview: "warn",
  resultUnknown: "warn",
  done: "ok",
} satisfies Record<Schemas.Verdict, Health>

/** `installed`: it is there, and nothing says whether it serves. */
export type ComponentWord =
  | "unread"
  | "installFailed"
  | "removeFailed"
  | "down"
  | "incomplete"
  | "changed"
  | "installing"
  | "removing"
  | "update"
  | "running"
  | "installed"

export type ComponentEntry = {
  component: Schemas.Component
  capability: Schemas.Capability
  /** Absent when it is not installed. */
  installed?: {
    installation?: Schemas.Installation
    progress?: Progress
    word: ComponentWord
    health: Health
    /** The workload without a ready replica, of a component that is down. */
    down?: Schemas.ObjectReference
  }
}

/** A removal keeps the CRDs, so CRDs alone are not an installed component. */
const isInstalled = (installation: Schemas.Installation) =>
  installation.running ||
  installation.source === "zeabur" ||
  (installation.unstarted?.length ?? 0) > 0

const healthOf: Record<Exclude<ComponentWord, "update">, Health> = {
  unread: "warn",
  installFailed: "fail",
  removeFailed: "fail",
  down: "fail",
  incomplete: "warn",
  changed: "warn",
  installing: "progress",
  removing: "progress",
  running: "ok",
  installed: "idle",
}

function wordOf(
  installation: Schemas.Installation | undefined,
  health: Schemas.ComponentHealth | undefined,
): ComponentWord {
  const need = needOf(installation, Boolean(health?.down))
  if (need === "apply") return installation?.unstarted?.length ? "incomplete" : "changed"
  return need ?? (health ? "running" : "installed")
}

function progressWord({ action, verdict }: Progress): ComponentWord {
  switch (verdict) {
    case "failed":
    case "failedAndTryingAgain":
      return action === "install" ? "installFailed" : "removeFailed"
    case "running":
    case "waiting":
      return action === "install" ? "installing" : "removing"
    default:
      return "incomplete"
  }
}

/** An install that ended shows the health of its workload. */
function finished(
  installation: Schemas.Installation | undefined,
  health: Schemas.ComponentHealth | undefined,
): NonNullable<ComponentEntry["installed"]> {
  const running = health?.down ? "down" : "running"
  const word = health ? running : "installed"
  return { installation, word, health: healthOf[word], down: health?.down ?? undefined }
}

function stateOf(
  installation: Schemas.Installation | undefined,
  health: Schemas.ComponentHealth | undefined,
  job: Job | undefined,
): NonNullable<ComponentEntry["installed"]> {
  if (job === "unread") return { installation, word: job, health: healthOf[job] }
  if (job) {
    if (job.verdict === "done") return finished(installation, health)
    return {
      installation,
      progress: job,
      word: progressWord(job),
      health: progressHealth[job.verdict],
    }
  }
  const word = wordOf(installation, health)
  return {
    installation,
    word,
    health: word === "update" ? (health ? "ok" : "idle") : healthOf[word],
    down: word === "down" ? (health?.down ?? undefined) : undefined,
  }
}

/** Every component of the catalog, with what is installed of it. `health` is absent while it is
 * not read, and then no component shows as running. */
export const entriesOf = (
  capabilities: Schemas.Capability[],
  health: Schemas.ComponentHealth[] | undefined,
  jobs: ReadonlyMap<string, Job>,
): ComponentEntry[] =>
  capabilities.flatMap((capability) =>
    capability.components.map((component) => {
      const installation = capability.installations.find(
        (i) => i.component === component.id && isInstalled(i),
      )
      const progress = jobs.get(component.id)
      const job =
        progress !== "unread" && progress?.action === "remove" && progress.verdict === "done"
          ? undefined
          : progress
      if (!installation && !job) return { component, capability }
      const state = health?.find((h) => h.component === component.id)
      return { component, capability, installed: stateOf(installation, state, job) }
    }),
  )

const order: ComponentWord[][] = [
  ["installFailed", "removeFailed", "down"],
  ["unread", "incomplete", "changed", "installing", "removing"],
  ["update"],
]
const rankOf = (word: ComponentWord) => {
  const rank = order.findIndex((words) => words.includes(word))
  return rank < 0 ? order.length : rank
}

const byName = (a: ComponentEntry, b: ComponentEntry) =>
  a.component.displayName.localeCompare(b.component.displayName, "en")

/** The installed components: what is down first, then what needs a decision, then updates. */
export const installedOf = (entries: ComponentEntry[]) =>
  entries
    .filter((e): e is ComponentEntry & Required<Pick<ComponentEntry, "installed">> =>
      Boolean(e.installed),
    )
    .sort((a, b) => rankOf(a.installed.word) - rankOf(b.installed.word) || byName(a, b))

/** The other components, by name. */
export const installableOf = (entries: ComponentEntry[]) =>
  entries.filter((e) => !e.installed).sort(byName)

/** The idle memory of `entries` together, as Zeabur Catalog measured it. */
export const idleMemory = (entries: ComponentEntry[]) =>
  entries.reduce((sum, e) => sum + (e.component.memory?.idle.memoryBytes ?? 0), 0)

/** No component of its capability runs on this cluster. */
export const notHere = ({ capability, installed }: ComponentEntry) =>
  !installed && !capability.existing && !capability.install

/** The components that check for or block attacks: the cluster's Security page shows what they
 * found. */
export const securityComponents: readonly string[] = ["trivy-operator", "falco", "crowdsec"]
