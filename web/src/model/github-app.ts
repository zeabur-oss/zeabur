// The cluster's GitHub App, as the web interface shows it: its name on GitHub, where GitHub sends
// the browser back, and the repositories a project may pick from.
import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { resourceOf } from "@/lib/status"

/** Cluster → GitHub, where GitHub sends the browser back after making the App. */
export const CALLBACK_PATH = "/cluster/github-app"

const NAME_LIMIT = rules["GitHubManifestRequest.name"].maxLength

export const appName = (cluster: string): string =>
  `Zeabur ${cluster.trim()}`.slice(0, NAME_LIMIT).trim()

export function nameProblem(name: string): "empty" | "long" | undefined {
  const value = name.trim()
  if (value === "") return "empty"
  return [...value].length > NAME_LIMIT ? "long" : undefined
}

export function webhookProblem(url: string): "invalid" | undefined {
  const value = url.trim()
  return value === "" || /^https:\/\/[^\s/]+/.test(value) ? undefined : "invalid"
}

export interface GitHubRepository {
  installationId: number
  account: string
  fullName: string
  defaultBranch: string
  private: boolean
}

/** After a reinstall the newest snapshot wins, including for pasted Git URLs. */
export function repositoriesOf(data: Schemas.ProjectGitHubApp | undefined): GitHubRepository[] {
  const byName = new Map<string, GitHubRepository>()
  const installations = [...(data?.installations ?? [])].sort(
    (a, b) => Date.parse(b.refreshedAt) - Date.parse(a.refreshedAt) || b.id - a.id,
  )
  for (const { id, account, repositories } of installations) {
    for (const repo of repositories) {
      const key = repo.fullName.toLowerCase()
      if (!byName.has(key)) byName.set(key, { installationId: id, account, ...repo })
    }
  }
  return [...byName.values()].sort((a, b) => a.fullName.localeCompare(b.fullName))
}

/** The projects of an installation in one of `states`. */
export const projectsIn = (
  { grants }: Pick<Schemas.GitHubInstallation, "grants">,
  ...states: Schemas.GitHubGrantState[]
): string[] => grants.filter((g) => states.includes(g.state)).map((g) => g.namespace)

/** The projects to offer for a grant: every project, and what the grant names already. */
export const grantChoices = (projects: readonly string[], granted: readonly string[]): string[] =>
  [...new Set([...projects, ...granted])].sort((a, b) => a.localeCompare(b))

/** What the Git form offers a project that cannot pick a GitHub repository yet. */
export type ConnectStep =
  | { step: "ask" }
  | { step: "create" }
  | { step: "install"; installUrl: string }
  | { step: "grant"; installations: Schemas.GitHubInstallation[] }
  /** An administrator first has something to do in the cluster's settings. */
  | { step: "settings" }
  | { step: "problem" }

export function connectStep(
  data: Schemas.GitHubApp | undefined,
  project: string,
): ConnectStep | undefined {
  if (!data) return undefined
  if (data.canChange.denied) return { step: "ask" }
  if (!data.app)
    return data.errors.some((e) => resourceOf(e) === "secrets")
      ? { step: "ask" }
      : { step: "create" }
  if (!data.installations) return { step: "problem" }
  // A `*` grant already covers the project; narrowing it to a list would take it from the rest.
  const grantable = data.installations.filter(
    (i) => !i.missing && !i.everyNamespace && !projectsIn(i, "granted").includes(project),
  )
  // Adding a project saves the whole list, so a list to check is saved where it can be seen.
  const ready = data.builderUpdate
    ? []
    : grantable.filter((i) => projectsIn(i, "unsaved").length === 0)
  if (ready.length > 0) return { step: "grant", installations: ready }
  if (grantable.length > 0) return { step: "settings" }
  return { step: "install", installUrl: data.app.installUrl }
}

/** The projects of a grant with `project` added. */
export const withProject = (namespaces: readonly string[], project: string): string[] =>
  grantChoices([project], namespaces)

/** The granted repository an address names, as the server read it, which the App can then read. */
export function grantedRepository(
  repositories: readonly GitHubRepository[],
  repo: Pick<Schemas.GitRepository, "host" | "path"> | undefined,
): GitHubRepository | undefined {
  if (repo?.host !== "github.com") return undefined
  const name = repo.path.toLowerCase()
  return repositories.find((r) => r.fullName.toLowerCase() === name)
}
