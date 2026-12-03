// PROTOTYPE (VITE_PROTO_BACKUPS=1): a service as the parts it is made of. `partsOf` stands in for
// the ServiceParts the server would answer (zeabur#1350); the page only shows them.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import type { ComponentType, SVGProps } from "react"
import CaretRightIcon from "~icons/ph/caret-right"
import ClockIcon from "~icons/ph/clock"
import CubeIcon from "~icons/ph/cube"
import GlobeIcon from "~icons/ph/globe"
import HardDrivesIcon from "~icons/ph/hard-drives"
import ListIcon from "~icons/ph/list-bullets"
import RocketIcon from "~icons/ph/rocket-launch"

import type { Schemas } from "@/api/client"
import { backupsQuery, projectQuery } from "@/api/queries"
import { Ago } from "@/components/bits"
import { StatusDot } from "@/components/status"
import { serviceLink } from "@/lib/place"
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
  deploy: { image?: string | null; since?: string | null }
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
    deploy: { image: containers[0]?.image ?? service.image, since: service.createdAt },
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
  summary: React.ReactNode
  health?: Health
  to: ServicePlace
}

function rowsOf(parts: ServiceParts): Row[] {
  const { instances, disks, domains, addresses, deploy, variables, runs } = parts
  const failedBackup = disks.find((d) => d.backup?.health === "fail")
  return [
    {
      icon: CubeIcon,
      name: "實例",
      summary:
        instances.want === 0 ? "已停止" : `${instances.ready} / ${instances.want} 個正在執行`,
      health: instances.health,
      to: "deployments",
    },
    ...(disks.length > 0
      ? [
          {
            icon: HardDrivesIcon,
            name: "磁碟",
            summary: (
              <>
                {disks.map((d) => `${d.claim}${d.size ? ` ${d.size}` : ""}`).join("、")}
                {failedBackup?.backup ? (
                  <>
                    ，最近一次備份失敗（<Ago iso={failedBackup.backup.at} />）
                  </>
                ) : disks.some((d) => d.backup) ? (
                  "，最近一次備份成功"
                ) : (
                  "，沒有備份"
                )}
              </>
            ),
            health: worst(disks.map((d) => d.backup?.health ?? "ok")),
            to: "storage" as const,
          },
        ]
      : []),
    {
      icon: GlobeIcon,
      name: "網域",
      summary:
        domains.length > 0
          ? domains.map((d) => d.host).join("、")
          : addresses.length > 0
            ? `只有內部位址 ${addresses.join("、")}`
            : "沒有對外網址",
      to: "networking",
    },
    {
      icon: RocketIcon,
      name: "建置與部署",
      summary: (
        <>
          <span translate="no" className="font-mono text-xs">
            {deploy.image?.split("/").pop() ?? "沒有映像"}
          </span>
          {deploy.since ? (
            <>
              ，<Ago iso={deploy.since} />建立
            </>
          ) : null}
        </>
      ),
      to: "deployments",
    },
    {
      icon: ListIcon,
      name: "變數",
      summary:
        variables.own + variables.imported === 0
          ? "沒有設定"
          : [
              variables.own > 0 ? `${variables.own} 個變數` : "",
              variables.imported > 0 ? `從 ${variables.imported} 個來源匯入` : "",
            ]
              .filter(Boolean)
              .join("，"),
      to: "variables",
    },
    ...(runs
      ? [
          {
            icon: ClockIcon,
            name: "排程執行",
            summary: `排程 ${runs.schedule}`,
            to: "schedule" as const,
          },
        ]
      : []),
  ]
}

export function Parts({ project, service }: { project: string; service: Service }) {
  const data = useQuery({ ...projectQuery(project), select: undefined }).data
  const backups = useQuery(backupsQuery(project)).data
  if (!data) return null
  const rows = rowsOf(partsOf(service, data, backups))
  return (
    <section aria-labelledby="parts" className="rounded-xl border border-v2-border bg-card">
      <h2 id="parts" className="px-5 pt-4 pb-2 text-sm font-medium">
        組成
      </h2>
      <ul>
        {rows.map((r) => (
          <li key={r.name} className="border-t border-rule">
            <Link
              {...serviceLink(project, service, { tab: r.to })}
              className="flex items-center gap-3 px-5 py-3 type-body hover:bg-hover max-sm:flex-wrap"
            >
              <r.icon className="size-4 shrink-0 text-secondary" aria-hidden="true" />
              <span className="w-24 shrink-0">{r.name}</span>
              <span className="min-w-0 flex-1 truncate text-secondary max-sm:basis-full max-sm:pl-7 max-sm:whitespace-normal">
                {r.summary}
              </span>
              {r.health && r.health !== "ok" ? <StatusDot health={r.health} /> : null}
              <CaretRightIcon className="size-3.5 shrink-0 text-tertiary max-sm:hidden" aria-hidden="true" />
            </Link>
          </li>
        ))}
      </ul>
    </section>
  )
}
