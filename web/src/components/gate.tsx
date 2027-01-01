import { useQueries, useQuery } from "@tanstack/react-query"
import { useParams } from "@tanstack/react-router"
import { MenuItem } from "@zeabur-oss/design-system/components/menu"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { cloneElement, type ReactElement, type ReactNode } from "react"
import LockSimpleIcon from "~icons/ph/lock-simple"

import { unreadWhy, type Schemas } from "@/api/client"
import { clusterAdminQuery } from "@/api/members"
import { pageQuery } from "@/api/pages"
import { clusterQuery } from "@/api/queries/cluster"
import { namespaceQuery } from "@/api/queries/projects"
import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import { anyOpen, type Answers, type Page } from "@/model/pages"

type Permission = Schemas.AccessReview

/** What a control does, for the sentence that says it is closed. */
export type Action =
  | "deploy"
  | "deployFromGit"
  | "build"
  | "changeServices"
  | "deleteServices"
  | "scale"
  | "readSecrets"
  | "changeSecrets"
  | "changeConfig"
  | "changeDomains"
  | "createServices"
  | "changeStorage"
  | "changeDatabases"
  | "changeObjectStorage"
  | "backUpDatabases"
  | "backUpVolumes"
  | "restoreVolumes"
  | "openTerminal"
  | "portForward"
  | "changeNetworkPolicies"
  | "changeObject"
  | "deleteObject"
  | "changeMembers"
  | "changeApiTokens"
  | "changeNodes"
  | "deleteNodes"
  | "changeBackups"
  | "restoreBackups"
  | "changeNotifications"
  | "testNotifications"
  | "changeS3Destinations"
  | "changeBuildLimits"

/** Who can give the missing permission: a project admin or a cluster administrator. */
export type Asked = "project" | "cluster"

/** An action is open, or closed because kube-apiserver said no. */
export type Gate = { open: true } | { open: false; action: Action; ask: Asked }

const open: Gate = { open: true }

/** Only a definite denial closes an action: an undecided review (another authorizer may allow it) and an
 * answer not yet read stay open, and the plan's dry run decides. */
export function gateOf(action: Action, permission: Permission | undefined, ask: Asked): Gate {
  if (!permission?.denied) return open
  return { open: false, action, ask }
}

/** A change in a project: denied when the project is read-only for the person, unknown when that
 * is not known. */
export const projectPermission = (readOnly: boolean | null | undefined): Permission =>
  readOnly === true ? { allowed: false, denied: true } : { allowed: readOnly === false }

/** A change of one object: denied when the project is read-only or the object's own review says
 * no. */
export const objectPermission = (
  readOnly: boolean | null | undefined,
  own: Permission | undefined,
): Permission | undefined => (readOnly === true ? { allowed: false, denied: true } : own)

/** Whether the person may do `action` in `project`: a change is closed when the project is
 * read-only for them, a read when its own review refuses it; otherwise the plan's dry run
 * decides. */
export function useGate(project: string | undefined, action: Action): Gate {
  return useGates(project)(action)
}

/** `useGate` in the project of the current route, for a control deep in a page. */
export function useHereGate(action: Action): Gate {
  const { project } = useParams({ strict: false }) as { project?: string }
  return useGate(project, action)
}

/** Every action in a project at once, for a page with many actions. */
export function useGates(project: string | undefined): (action: Action) => Gate {
  const namespace = useQuery({ ...namespaceQuery(project ?? ""), enabled: Boolean(project) })
  const permission = projectPermission(namespace.data?.readOnly)
  // A read is not closed by a read-only project; it has its own review.
  const readSecrets = namespace.data?.canReadSecrets
  return (action) => gateOf(action, action === "readSecrets" ? readSecrets : permission, "project")
}

export function useClusterGate(action: keyof Schemas.ClusterRights): Gate {
  const cluster = useQuery(clusterQuery)
  return gateOf(action, cluster.data?.can[action], "cluster")
}

export function useClusterAdmin(): boolean {
  return useQuery(clusterAdminQuery).data?.allowed === true
}

/** Why an action is closed, in a sentence; nothing when it is open. */
export function useGateReason(): (gate: Gate) => string | undefined {
  const t = useT()
  return (g) => {
    if (g.open) return undefined
    const action = t(`gate.action.${g.action}`)
    return g.ask === "project" ? t("gate.askProject", action) : t("gate.askCluster", action)
  }
}

/** A control the person may not use: disabled, with the missing action in a tooltip. */
export function GateTip({
  gate: g,
  className,
  children,
}: {
  gate: Gate
  /** For the wrapper a closed control gets, such as the child's own responsive visibility. */
  className?: string
  children: ReactElement
}) {
  const reason = useGateReason()(g)
  if (!reason) return children
  const disabled = cloneElement(children as ReactElement<{ disabled?: boolean }>, {
    disabled: true,
  })
  return (
    <Tooltip content={reason}>
      <span className={cn("inline-flex", className)} tabIndex={0}>
        {disabled}
        <span className="sr-only">{reason}</span>
      </span>
    </Tooltip>
  )
}

/** A menu item the person may not use: disabled, with the missing action under its label. */
export function GatedMenuItem({
  gate: g,
  blocked,
  disabled,
  testid,
  className,
  onClick,
  render,
  children,
}: {
  gate: Gate
  /** Why it can't be used now, although the person may. */
  blocked?: string
  disabled?: boolean
  testid?: string
  className?: string
  onClick?: () => void
  render?: ReactElement
  children: ReactNode
}) {
  const reason = useGateReason()(g) ?? blocked
  if (!reason)
    return (
      <MenuItem
        data-testid={testid}
        disabled={disabled}
        className={className}
        onClick={onClick}
        render={render}
      >
        {children}
      </MenuItem>
    )
  return (
    <DisabledMenuItem reason={reason} className={className}>
      {children}
    </DisabledMenuItem>
  )
}

export function DisabledMenuItem({
  reason,
  className,
  children,
}: {
  reason: string
  className?: string
  children: ReactNode
}) {
  return (
    <MenuItem disabled className={className}>
      <span className="flex min-w-0 flex-col gap-0.5">
        <span className="flex items-center gap-2.5">{children}</span>
        <span className="type-meta">{reason}</span>
      </span>
    </MenuItem>
  )
}

/** One line over a form the person may not change: its fields are disabled, and a field
 * shows no tooltip. */
export function GateNote({ gate: g }: { gate: Gate }) {
  const reason = useGateReason()(g)
  if (!reason) return null
  return (
    <p className="flex items-center gap-2 type-meta text-muted-foreground">
      <LockSimpleIcon aria-hidden="true" className="size-3.5 shrink-0" />
      {reason}
    </p>
  )
}

/** Whether any of `pages` is open, and whether that is still being asked. An answer not yet known counts as no; `error` is why the server could not give one. */
export function usePages(pages: Page[]) {
  const queries = useQueries({ queries: pages.map(pageQuery) })
  const answers: Answers = {}
  pages.forEach((page, i) => {
    answers[page] = queries[i]?.data
  })
  return {
    open: anyOpen(answers, pages),
    pending: queries.some((query) => query.isPending),
    error: queries.map(unreadWhy).find(Boolean),
  }
}
