// The form of the cluster's AI builder: which changes need the key again, the request it sends,
// and what an apply left undone.
import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"

export type AiSettings = Schemas.AiBuilderSettings
type SetRequest = Extract<Schemas.AiBuilderRequest, { op: "set" }>

interface Provider {
  name: string
  /** Where a key is made. */
  keys: string
  /** Where the names of its models are. */
  models: string
  address: string
  keyExample: string
}

const providers: Record<string, Provider> = {
  anthropic: {
    name: "Anthropic",
    keys: "https://platform.claude.com/settings/keys",
    models: "https://platform.claude.com/docs/en/about-claude/models/overview",
    address: "https://api.anthropic.com",
    keyExample: "sk-ant-…",
  },
  openai: {
    name: "OpenAI",
    keys: "https://platform.openai.com/api-keys",
    models: "https://developers.openai.com/api/docs/models",
    address: "https://api.openai.com/v1",
    keyExample: "sk-…",
  },
  "gcp.gemini": {
    name: "Google Gemini",
    keys: "https://aistudio.google.com/apikey",
    models: "https://ai.google.dev/gemini-api/docs/models",
    address: "https://generativelanguage.googleapis.com",
    keyExample: "AIza…",
  },
  openrouter: {
    name: "OpenRouter",
    keys: "https://openrouter.ai/settings/keys",
    models: "https://openrouter.ai/models",
    address: "https://openrouter.ai/api/v1",
    keyExample: "sk-or-…",
  },
}

export const providerOf = (id: string): Provider | undefined => providers[id]
/** A provider set in YAML may be one the form does not know. */
export const providerName = (id: string) => providers[id]?.name ?? id
export const providerChoices = (current: string) => [
  ...new Set([...Object.keys(providers), current]),
]

const GENERATED = /^zeabur-ai-builder-[0-9a-f]{32}$/

/** The sign-in set in YAML in place of a key saved here. */
export function ownSignIn({ agent }: AiSettings) {
  const credential = agent?.credential ?? undefined
  return credential?.type === "secret" && GENERATED.test(credential.name) ? undefined : credential
}

export interface AiForm {
  provider: string
  key: string
  model: string
  address: string
  projects: string[]
  /** An API key replaces the sign-in set in YAML. */
  useKey: boolean
}

const projectsOn = (settings: AiSettings) =>
  settings.projects.filter((p) => p.state === "on").map((p) => p.project)

/** The form as things are now, with `project` checked too. */
export const aiForm = (settings: AiSettings, project?: string): AiForm => ({
  provider: settings.agent?.provider ?? "anthropic",
  key: "",
  model: settings.agent?.model ?? "",
  address: settings.baseUrl ?? "",
  projects: [...new Set([...projectsOn(settings), ...(project ? [project] : [])])],
  useKey: false,
})

/** Another provider has other models and another address. */
export const withProvider = (settings: AiSettings, form: AiForm, provider: string): AiForm =>
  provider === settings.agent?.provider
    ? { ...form, provider, model: settings.agent.model ?? "", address: settings.baseUrl ?? "" }
    : { ...form, provider, model: "", address: "" }

const keepsSignIn = (settings: AiSettings, form: AiForm) => !!ownSignIn(settings) && !form.useKey

/** The checked projects that have no key yet. */
export const projectsAdded = (settings: AiSettings, form: AiForm) =>
  settings.projects
    .filter((p) => form.projects.includes(p.project) && p.state !== "on" && p.state !== "unknown")
    .map((p) => p.project)

/** Why the key must be typed: a first one, another provider or address, or more projects. The key
 * is only in the projects, so nothing here can copy it. */
export function keyNeed(
  settings: AiSettings,
  form: AiForm,
): "first" | "other" | "added" | undefined {
  if (keepsSignIn(settings, form)) return undefined
  const first = !settings.agent || form.useKey
  if (first) return form.projects.length > 0 || form.useKey ? "first" : undefined
  const { provider } = settings.agent ?? {}
  if (form.provider !== provider || form.address.trim() !== (settings.baseUrl ?? "")) return "other"
  return projectsAdded(settings, form).length > 0 ? "added" : undefined
}

export function addressProblem(address: string): boolean {
  const text = address.trim()
  if (text === "") return false
  const url = URL.parse(text)
  return (
    text.length > rules["AiBuilderRequest.set.baseUrl"].maxLength ||
    !url ||
    !/^https?:$/.test(url.protocol) ||
    /[?#@\s]/.test(text)
  )
}

/** What the form asks for; nothing while it is not complete. */
export function aiRequest(settings: AiSettings, form: AiForm): SetRequest | undefined {
  const model = form.model.trim()
  const key = form.key.trim()
  if (!model || addressProblem(form.address) || (keyNeed(settings, form) && !key)) return undefined
  const kept = keepsSignIn(settings, form)
  const baseUrl = form.address.trim()
  return {
    op: "set",
    provider: form.provider,
    model,
    ...(baseUrl ? { baseUrl } : {}),
    ...(key && !kept ? { key } : {}),
    projects: (kept ? projectsOn(settings) : form.projects).toSorted(),
    ...(form.useKey ? { useApiKey: true } : {}),
  }
}

/** The projects whose key the provider refused, and when it last did. */
export function refusedKeys({ projects }: AiSettings) {
  const refused = projects.filter((p) => p.refusedAt)
  const at = refused.map((p) => p.refusedAt ?? "").toSorted()
  return refused.length > 0
    ? { projects: refused.map((p) => p.project), at: at[at.length - 1] }
    : undefined
}

export interface Undone {
  project: string
  issue?: Schemas.AiIssue
  leftoverKeys: string[]
  unusedKey: boolean
  /** It can or cannot use AI, against what was asked. */
  still?: "on" | "off"
}

/** What an apply did: everything, everything with something left to clean up or check, nothing, or
 * nobody can tell. */
export interface Outcome {
  kind: "done" | "unconfirmed" | "failed" | "unknown"
  issue?: Schemas.AiIssue
  undone: Undone[]
}

export function aiOutcome(
  request: Schemas.AiBuilderRequest,
  { builderProblem, projects }: Schemas.AiBuilderApplied,
): Outcome {
  const issue = builderProblem ?? undefined
  const wanted = (project: string) => request.op === "set" && request.projects.includes(project)
  const undone = projects
    .map((p): Undone => {
      const on = p.state === "on"
      return {
        project: p.project,
        issue: p.problem ?? undefined,
        leftoverKeys: p.leftoverKeys,
        unusedKey: p.unusedKey && p.leftoverKeys.length === 0,
        still: !issue && !p.problem && on !== wanted(p.project) ? (on ? "on" : "off") : undefined,
      }
    })
    .filter((p) => p.issue || p.unusedKey || p.still || p.leftoverKeys.length > 0)
  if (issue) return { kind: issue === "unknown" ? "unknown" : "failed", issue, undone }
  return { kind: undone.length > 0 ? "unconfirmed" : "done", undone }
}
