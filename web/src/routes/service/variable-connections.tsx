import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { lazy, Suspense, useState } from "react"
import DotsThreeIcon from "~icons/ph/dots-three"
import PlugsIcon from "~icons/ph/plugs"
import PlugsConnectedIcon from "~icons/ph/plugs-connected"
import StackIcon from "~icons/ph/stack"
import TrashIcon from "~icons/ph/trash"

import type { Schemas } from "@/api/client"
import { projectQuery } from "@/api/queries"
import { GatedMenuItem, GateTip } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useT } from "@/i18n"
import { databaseLink } from "@/lib/place"
import type { Database } from "@/model/databases"
import type { Gate } from "@/components/gate"
import { variableSourcesOf, type Service } from "@/model/service"

const UseShared = lazy(() => import("@/routes/service/use-shared"))

/** At phone width the label does not fit next to the other header actions. */
export function ConnectButton({ gate, onClick }: { gate: Gate; onClick: () => void }) {
  const t = useT()
  return (
    <>
      <GateTip gate={gate} className="max-sm:hidden">
        <Button variant="outline" size="sm" className="max-sm:hidden" onClick={onClick}>
          <PlugsConnectedIcon aria-hidden="true" data-icon="inline-start" />
          {t("connect.addToService")}
        </Button>
      </GateTip>
      <GateTip gate={gate} className="sm:hidden">
        <Button
          variant="outline"
          size="icon-sm"
          className="sm:hidden"
          aria-label={t("connect.addToService")}
          onClick={onClick}
        >
          <PlugsConnectedIcon aria-hidden="true" />
        </Button>
      </GateTip>
    </>
  )
}

export function StopImport({
  imported,
  container,
  multi,
  editing,
  managed,
  gate,
  planner,
  workload,
}: {
  imported: Schemas.ImportedEnv
  container: string
  multi: boolean
  editing: boolean
  managed: string | undefined
  gate: Gate
  planner: ReturnType<typeof usePlanner>
  workload: Schemas.WorkloadRef
}) {
  const t = useT()
  const name = imported.source.name
  if (editing || managed || imported.readOnly || !name) return null
  const stop = () =>
    planner.plan({
      title: t("useShared.stop", name),
      service: workload,
      changes: [
        {
          op: "envImport",
          workload,
          container: multi ? container : undefined,
          kind: imported.source.kind === "Secret" ? "Secret" : "ConfigMap",
          name,
          remove: true,
        },
      ],
    })
  return (
    <GateTip gate={gate}>
      <Button
        variant="muted"
        size="icon-xs"
        aria-label={t("useShared.stop", name)}
        title={t("useShared.stop", name)}
        onClick={stop}
      >
        <TrashIcon aria-hidden="true" />
      </Button>
    </GateTip>
  )
}

/** Removes a variable that reads one key of a config file or secret; the object stays. */
export function StopReference({
  env,
  container,
  multi,
  editing,
  managed,
  gate,
  planner,
  workload,
}: {
  env: Schemas.EnvVar
  container: string
  multi: boolean
  editing: boolean
  managed: string | undefined
  gate: Gate
  planner: ReturnType<typeof usePlanner>
  workload: Schemas.WorkloadRef
}) {
  const t = useT()
  const source = env.source.name
  const shared = env.source.kind === "ConfigMap" || env.source.kind === "Secret"
  if (editing || managed || !shared || !source) return null
  const label = t("vars.removeReference", env.name, source)
  const stop = () =>
    planner.plan({
      title: label,
      service: workload,
      changes: [
        {
          op: "env",
          workload,
          container: multi ? container : undefined,
          changes: [{ op: "remove", name: env.name }],
        },
      ],
      summary: {
        lines: [
          t("vars.removeReferenceSaid", workload.name, env.name),
          t("vars.referenceKept", source),
        ],
        action: t("action.removeVariable"),
      },
    })
  return (
    <GateTip gate={gate}>
      <Button variant="muted" size="icon-xs" aria-label={label} title={label} onClick={stop}>
        <TrashIcon aria-hidden="true" />
      </Button>
    </GateTip>
  )
}

export function UseSharedEntry({
  project,
  service,
  editing,
  managed,
  gate,
}: {
  project: string
  service: Service
  editing: boolean
  managed: string | undefined
  gate: Gate
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const sources = variableSourcesOf(useQuery(projectQuery(project)).data?.resources ?? [])
  if (editing || managed || sources.length === 0) return null
  return (
    <div>
      <GateTip gate={gate}>
        <Button variant="outline" size="sm" data-testid="use-shared" onClick={() => setOpen(true)}>
          <StackIcon aria-hidden="true" data-icon="inline-start" />
          {t("useShared.open")}
        </Button>
      </GateTip>
      {open ? (
        <Suspense fallback={null}>
          <UseShared project={project} service={service} onClose={() => setOpen(false)} />
        </Suspense>
      ) : null}
    </div>
  )
}

export function DisconnectMenu({
  name,
  gate,
  onDisconnect,
}: {
  name: string
  gate: Gate
  onDisconnect: () => void
}) {
  const t = useT()
  return (
    <Menu>
      <MenuTrigger
        render={
          <Button variant="muted" size="icon-xs" aria-label={t("connect.actionsFor", name)} />
        }
      >
        <DotsThreeIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent align="end">
        <GatedMenuItem gate={gate} onClick={onDisconnect}>
          <PlugsIcon aria-hidden="true" />
          {t("connect.disconnect")}
        </GatedMenuItem>
      </MenuContent>
    </Menu>
  )
}

/** A variable a database gives: its name, linking to it; the Secret and key behind it on hover. */
export function FromDatabase({
  project,
  database,
  detail,
}: {
  project: string
  database: Database
  detail?: string
}) {
  const t = useT()
  const link = (
    <Link
      {...databaseLink(project, database)}
      className="inline-flex min-w-0 items-center gap-1 truncate type-meta text-secondary hover:underline"
    >
      <PlugsConnectedIcon className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
      <span className="truncate">{t("vars.fromDatabase", database.name)}</span>
    </Link>
  )
  return detail ? <Tooltip content={detail}>{link}</Tooltip> : link
}
