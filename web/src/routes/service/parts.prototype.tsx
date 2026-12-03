// PROTOTYPE (VITE_PROTO_BACKUPS=1): a service as the parts it is made of, in the sidebar. `partsOf` stands in for
// the ServiceParts the server would answer (zeabur#1350); the page only shows them.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import type { ComponentType, SVGProps } from "react"
import ClockIcon from "~icons/ph/clock"
import CubeIcon from "~icons/ph/cube"
import GlobeIcon from "~icons/ph/globe"
import HardDrivesIcon from "~icons/ph/hard-drives"
import ListIcon from "~icons/ph/list-bullets"
import RocketIcon from "~icons/ph/rocket-launch"

import type { Schemas } from "@/api/client"
import { backupsQuery, projectQuery } from "@/api/queries"
import { StatusDot } from "@/components/status"
import { serviceLink, usePlace } from "@/lib/place"
import { SidebarItem } from "@zeabur-oss/design-system/components/sidebar"
import type { ServicePlace } from "@/routes/search"
import type { Health, Project, Service } from "@/model/service"

interface LastRun {
  health: Health
  at?: string | null
}

export interface ServiceParts {
  instances: { ready: number; want: number; health: Health }
  disks: { claim: string; size?: string | null; path: string; backup?: LastRun }[]
  domains: { host: string }[]
  addresses: string[]
  variables: { own: number; imported: number }
  runs?: { schedule: string; last?: LastRun }
}

const outcome: Record<Schemas.BackupOutcome, Health> = {
  succeeded: "ok",
  partiallyFailed: "warn",
  failed: "fail",
  running: "progress",
  unknown: "idle",
}

export function partsOf(
  service: Service,
  project: Project,
  backups?: Schemas.ProjectBackups,
): ServiceParts {
  const containers = (service.containers ?? []).filter((c) => !c.init)
  const mounts = containers.flatMap((c) => c.mounts ?? []).filter((m) => m.claimName)
  const want = service.replicas?.desired ?? 0
  const ready = service.replicas?.ready ?? 0
  const routes = project.routes.filter((r) => service.routeNames.includes(r.name))
  return {
    instances: {
      ready,
      want,
      health: want === 0 ? "idle" : ready >= want ? "ok" : ready > 0 ? "warn" : "fail",
    },
    disks: mounts
      .filter((m, i) => mounts.findIndex((x) => x.claimName === m.claimName) === i)
      .map((m) => {
        const run = backups?.coverage.find(
          (c) => c.target.kind === "volume" && c.target.name === m.claimName,
        )?.lastRun
        return {
          claim: m.claimName!,
          size: m.size,
          path: m.mountPath,
          backup: run
            ? { health: outcome[run.outcome], at: run.finishedAt ?? run.startedAt }
            : undefined,
        }
      }),
    domains: [...new Set(routes.flatMap((r) => r.hostnames))].map((host) => ({ host })),
    addresses: service.endpointNames,
    variables: {
      own: containers.reduce((n, c) => n + (c.env?.length ?? 0), 0),
      imported: containers.reduce((n, c) => n + (c.importedEnv?.length ?? 0), 0),
    },
    runs: service.schedule ? { schedule: service.schedule.cron } : undefined,
  }
}

const worst = (healths: Health[]): Health =>
  healths.includes("fail") ? "fail" : healths.includes("warn") ? "warn" : "ok"

interface Row {
  icon: ComponentType<SVGProps<SVGSVGElement>>
  name: string
  hint?: string
  health?: Health
  to: ServicePlace
}

function rowsOf(parts: ServiceParts): Row[] {
  const { instances, disks, domains, addresses, variables, runs } = parts
  const vars = variables.own + variables.imported
  return [
    {
      icon: CubeIcon,
      name: "實例",
      hint: instances.want === 0 ? "已停止" : `${instances.ready}/${instances.want}`,
      health: instances.health,
      to: "deployments",
    },
    ...(disks.length > 0
      ? [
          {
            icon: HardDrivesIcon,
            name: "磁碟",
            hint: disks.map((d) => d.claim).join("、"),
            health: worst(disks.map((d) => d.backup?.health ?? "ok")),
            to: "storage" as const,
          },
        ]
      : []),
    {
      icon: GlobeIcon,
      name: "網域",
      hint: domains[0]?.host ?? addresses[0],
      to: "networking",
    },
    { icon: RocketIcon, name: "建置與部署", to: "deployments" },
    { icon: ListIcon, name: "變數", hint: vars > 0 ? String(vars) : undefined, to: "variables" },
    ...(runs ? [{ icon: ClockIcon, name: "排程執行", to: "schedule" as const }] : []),
  ]
}

/** The open service's parts, as rows under it in the project sidebar. */
export function SidebarParts({ project, service }: { project: string; service: Service }) {
  const data = useQuery({ ...projectQuery(project), select: undefined }).data
  const backups = useQuery(backupsQuery(project)).data
  const place = usePlace()
  if (!data) return null
  return rowsOf(partsOf(service, data, backups)).map((r) => (
    <SidebarItem
      key={r.name}
      tone="child"
      className="pl-6"
      render={<Link {...serviceLink(project, service, { tab: r.to })} />}
      icon={<r.icon aria-hidden="true" />}
      current={place.tab === r.to}
      trailing={r.health && r.health !== "ok" ? <StatusDot health={r.health} /> : undefined}
    >
      {r.name}
      {r.hint ? (
        <span translate="no" className="ml-1.5 truncate text-tertiary">
          {r.hint}
        </span>
      ) : null}
    </SidebarItem>
  ))
}
