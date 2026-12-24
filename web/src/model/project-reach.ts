// Which other projects may connect to a project, and what changes it.
import type { Schemas } from "@/api/client"

type Reach = Pick<
  Schemas.NetworkPolicyReachability,
  "policies" | "projectPolicy" | "allowedNamespaces"
>

/** The name of the policy Zeabur gives a project (zeabur-model `PROJECT_POLICY`). */
const PROJECT_POLICY = "zeabur-project"

/** Whether a deletion is of a policy that Connections from other projects writes (zeabur-model
 * `PROJECT_POLICY` and `allow_name`). */
export const isReachPolicy = ({
  resource,
  name,
}: {
  resource: { resource: string }
  name: string
}) =>
  resource.resource === "networkpolicies" &&
  (name === PROJECT_POLICY || name.startsWith("zeabur-allow-from-"))

export interface ReachChoice {
  /** Only the projects of `from` can connect. */
  closed: boolean
  from: string[]
}

/** What the project's rules say now. A rule that lets one project in keeps the others out, with or
 * without the project's own policy. */
export function reachOf({ projectPolicy, allowedNamespaces }: Reach): ReachChoice {
  const from = [...new Set(allowedNamespaces.map((a) => a.namespace))]
  return { closed: projectPolicy || from.length > 0, from }
}

/** The project's other network policies: they stay whatever is chosen, and can limit a service
 * further or let more in. */
export const otherPolicies = ({ policies, allowedNamespaces }: Reach): string[] =>
  policies.filter(
    (name) => name !== PROJECT_POLICY && !allowedNamespaces.some((a) => a.policy === name),
  )

export interface ReachEdit {
  isolate: boolean
  /** The policies to delete. */
  remove: string[]
  /** The projects that get a policy of their own. */
  allow: string[]
}

/** What makes `now` say `next`. A policy that lets several projects in is replaced when one of
 * them goes. */
export function reachEdit(now: Reach, next: ReachChoice): ReachEdit {
  const wanted = next.closed ? next.from : []
  const kept = (policy: string) =>
    now.allowedNamespaces
      .filter((a) => a.policy === policy)
      .every((a) => wanted.includes(a.namespace))
  const allowing = [...new Set(now.allowedNamespaces.map((a) => a.policy))]
  const open = new Set(now.allowedNamespaces.filter((a) => kept(a.policy)).map((a) => a.namespace))
  return {
    isolate: next.closed && !now.projectPolicy,
    remove: [
      ...(now.projectPolicy && !next.closed ? [PROJECT_POLICY] : []),
      ...allowing.filter((policy) => !kept(policy)),
    ],
    allow: wanted.filter((name) => !open.has(name)),
  }
}

/** One plan cannot delete and create the same object: a policy that lets another project in too,
 * under the name that the new one gets, is edited to what the new one says. */
export function oneChangeEach(changes: readonly Schemas.Change[]): Schemas.Change[] {
  const made = new Map(
    changes.flatMap((c) => (c.op === "create" && c.object ? [[c.object.metadata?.name, c]] : [])),
  )
  const removed = new Set(changes.flatMap((c) => (c.op === "delete" ? [c.name] : [])))
  return changes.flatMap((c): Schemas.Change[] => {
    if (c.op === "create") return removed.has(c.object?.metadata?.name ?? "") ? [] : [c]
    const next = c.op === "delete" ? made.get(c.name) : undefined
    if (c.op !== "delete" || !next) return [c]
    return [{ op: "edit", resource: c.resource, name: c.name, yaml: JSON.stringify(next.object) }]
  })
}
