import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { parseQuantity } from "@/lib/amount"
import type { AppTemplate } from "@/model/app-templates"
import { inputProblem } from "@/model/inputs"
import { textProblem } from "@/model/rules"
import { type Engine, memberChoices } from "@/model/databases"
import type { Resources } from "@/model/database-settings"

type Change = Schemas.Change

/** What a form makes from a template of Zeabur Catalog. */
export type TemplateFor = Engine | "objectStorage"

/** The Zeabur Catalog template that creates each. It gives a new database its starting CPU, memory
 * and disk. */
const TEMPLATES: Record<TemplateFor, string> = {
  postgresql: "postgresql",
  mongodb: "mongodb",
  mysql: "mysql",
  mariadb: "mariadb",
  dragonfly: "dragonfly",
  objectStorage: "seaweedfs",
}

/** The template of `engine`, among `templates`. */
export const templateOf = (engine: TemplateFor, templates: readonly AppTemplate[]) =>
  templates.find((t) => t.id === TEMPLATES[engine])

const templateInput = (template: AppTemplate | undefined, name: string) =>
  template?.inputs.find((i) => i.name === name)

/** Whether the template of `engine` is not among `templates` yet. */
export const missingTemplate = (engine: TemplateFor, templates: readonly AppTemplate[]) =>
  !templateOf(engine, templates)

/** The component the engine's template needs whose installation Zeabur has not finished: a
 * catalog update added a step that its plan has not applied. Unknown without `installations`. */
export function unfinishedRequirement(
  engine: TemplateFor,
  templates: readonly AppTemplate[],
  installations: readonly Schemas.Installation[] | undefined,
): Schemas.Requirement | undefined {
  return templateOf(engine, templates)?.requires.find((r) =>
    installations?.some((i) => i.component === r.component && (i.unstarted?.length ?? 0) > 0),
  )
}

/** Whether the form's storage is no size, or one the engine's template refuses. */
export function storageBad(form: NewDatabase, templates: readonly AppTemplate[]): boolean {
  const input = templateInput(templateOf(form.engine, templates), "storage")
  const storage = form.storage.trim()
  if (parseQuantity(storage) === undefined) return true
  return input !== undefined && inputProblem(input, storage) !== undefined
}

/** The versions the form offers, newest first. */
export function versionChoices(engine: Engine, templates: readonly AppTemplate[]): string[] {
  const template = templateOf(engine, templates)
  // MOCO fixes the image in the manifest. The version input of MariaDB and MongoDB is a pinned
  // image.
  if (engine !== "postgresql") return template ? [template.version] : []
  const choices = templateInput(template, "version")?.schema.enum ?? []
  return choices
    .map(Number)
    .toSorted((a, b) => b - a)
    .map(String)
}

/** The member counts the form offers: the template's choices or range, or the counts here. */
export function memberOptions(engine: Engine, templates: readonly AppTemplate[]): number[] {
  const schema = templateInput(templateOf(engine, templates), "members")?.schema
  if (schema?.enum) return schema.enum.map(Number)
  const { minimum, maximum } = schema ?? {}
  if (minimum == null || maximum == null) return memberChoices[engine]
  return Array.from({ length: maximum - minimum + 1 }, (_, i) => minimum + i)
}

/** The default of the template input `name`, as text. */
function inputDefault(template: AppTemplate | undefined, name: string): string | undefined {
  const value = templateInput(template, name)?.schema.default
  return value == null ? undefined : String(value)
}

/** What a new database of `engine` asks for per member: its template's defaults. A template sets
 * one `memory` for both, or `memoryRequest` and `memoryLimit`. */
export function startingResources(engine: Engine, templates: readonly AppTemplate[]): Resources {
  const template = templateOf(engine, templates)
  const at = (name: string) => inputDefault(template, name)
  const amounts = (entries: Record<string, string | undefined>) =>
    Object.fromEntries(Object.entries(entries).filter(([, v]) => v !== undefined))
  return {
    requests: amounts({ cpu: at("cpuRequest"), memory: at("memory") ?? at("memoryRequest") }),
    limits: amounts({ cpu: at("cpuLimit"), memory: at("memory") ?? at("memoryLimit") }),
  }
}

export interface NewDatabase {
  engine: Engine
  name: string
  /** One of `versionChoices`. */
  version: string
  members: number
  storage: string
  /** The StorageClass its volumes ask for; none for the cluster's default. */
  storageClass?: string
  /** Whether the operator updates it on its own; absent for an engine that cannot. */
  automaticUpdates?: boolean
}

/** The value of the MongoDB template's `updates` that turns automatic updates off. */
const UPDATES_OFF = "disabled"

/** The template's `updates`: the recommended patch releases of the version's line, as
 * `8.0-recommended`. */
function updatesInput({ automaticUpdates, version }: NewDatabase): string | undefined {
  if (automaticUpdates === undefined) return undefined
  return automaticUpdates ? `${version.split(".", 2).join(".")}-recommended` : UPDATES_OFF
}

/** Defaults for the form: one member on a single node, else three. The disk is the template's. */
const defaults: Record<Engine, { name: string; quorum: boolean }> = {
  postgresql: { name: "postgres", quorum: false },
  mongodb: { name: "mongodb", quorum: true },
  mysql: { name: "mysql", quorum: true },
  mariadb: { name: "mariadb", quorum: false },
  dragonfly: { name: "dragonfly", quorum: false },
}

export function newDatabase(
  engine: Engine,
  nodes: number,
  templates: readonly AppTemplate[] = [],
): NewDatabase {
  const d = defaults[engine]
  const version =
    engine === "postgresql" ? inputDefault(templateOf(engine, templates), "version") : undefined
  const updates = inputDefault(templateOf(engine, templates), "updates")
  return {
    engine,
    name: d.name,
    version: version ?? versionChoices(engine, templates)[0] ?? "",
    members: d.quorum && nodes > 1 ? 3 : 1,
    storage: inputDefault(templateOf(engine, templates), "storage") ?? "",
    ...(updates === undefined ? {} : { automaticUpdates: updates !== UPDATES_OFF }),
  }
}

/** The server refuses objects labelled with a longer name: the operators derive names from it
 * (`<name>-rs0-0`, `<name>-backups`, `moco-backup-<name>`). */
const NAME = rules.DatabaseName

export type NameProblem = "empty" | "invalid" | "long" | "taken"

export function nameProblem(name: string, taken: string[]): NameProblem | undefined {
  if (name === "") return "empty"
  const problem = textProblem(name, NAME)
  if (problem) return problem
  if (taken.includes(name)) return "taken"
  return undefined
}

/** The template change that creates the database, with the form's values as its inputs. The
 * template's own defaults give its CPU and memory. */
function fromTemplate(form: NewDatabase, template: AppTemplate): Change {
  const values: Record<string, string | undefined> = {
    [form.engine === "postgresql" ? "name" : "databaseName"]: form.name,
    version: form.engine === "postgresql" ? form.version : undefined,
    members: String(form.members),
    storage: form.storage,
    storageClass: form.storageClass,
    updates: updatesInput(form),
  }
  const inputs: Record<string, string> = {}
  for (const [name, value] of Object.entries(values)) {
    if (value && (form.engine !== "postgresql" || templateInput(template, name)))
      inputs[name] = value
  }
  return { op: "template", template: template.id, revision: template.revision, inputs }
}

/** The changes that create the database, which needs the engine's template in `templates`. */
export function createDatabase(form: NewDatabase, templates: readonly AppTemplate[]): Change[] {
  const template = templateOf(form.engine, templates)
  if (!template) throw new Error(`Zeabur offers no ${TEMPLATES[form.engine]} template`)
  return [fromTemplate(form, template)]
}
