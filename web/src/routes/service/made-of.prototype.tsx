// PROTOTYPE (VITE_PROTO_BACKUPS=1): the Kubernetes objects behind a service, folded away.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import CaretRightIcon from "~icons/ph/caret-right"
import { backupsQuery, projectQuery } from "@/api/queries"
import { addressOf, objectKey } from "@/lib/objects"
import { withoutBackups } from "@/model/backup-parts.prototype"
import { ownerChain } from "@/model/owners"
import { serviceId, type Service } from "@/model/service"

interface Row {
  kind: string
  name: string
  key?: string
}

const known = (kind: string, name: string): Row => {
  const address = addressOf(kind, name)
  return { kind, name, key: address ? objectKey(address) : undefined }
}

export function MadeOf({ project, service }: { project: string; service: Service }) {
  const data = useQuery({ ...projectQuery(project), select: undefined }).data
  const backups = useQuery(backupsQuery(project)).data
  if (!data) return null
  const owners = data.owners ?? []
  const rows: Row[] = [
    ...ownerChain(service, owners)
      .reverse()
      .map((o) => ({ kind: o.kind, name: o.metadata.name ?? "", key: o.id.split("/objects/")[1] })),
    known(service.kind, service.name),
    ...(service.endpointNames ?? []).map((n) => known("Service", n)),
    ...(service.routeNames ?? []).map((n) => known("Ingress", n)),
    ...(service.containers ?? [])
      .flatMap((c) => c.mounts ?? [])
      .flatMap((m) => (m.object ? [known(m.object.kind, m.object.name)] : [])),
    ...(withoutBackups(data, backups).volumeBackups.get(serviceId(service)) ?? []).map((b) => ({
      kind: b.schedule.kind,
      name: b.schedule.metadata.name ?? "",
      key: b.schedule.id.split("/objects/")[1],
    })),
  ].filter((r, i, all) => all.findIndex((x) => x.kind === r.kind && x.name === r.name) === i)
  return (
    <details className="group rounded-xl border border-v2-border bg-card">
      <summary className="flex cursor-pointer list-none items-center gap-2 px-5 py-3 type-body text-secondary hover:text-main">
        <CaretRightIcon className="size-3.5 transition-transform group-open:rotate-90" aria-hidden="true" />
        詳細
        <span className="type-nano text-tertiary">{rows.length} 個 Kubernetes 物件</span>
      </summary>
      <ul className="border-t border-rule">
        {rows.map((r) => (
          <li key={`${r.kind}/${r.name}`} className="border-t border-rule first:border-t-0">
            <Link
              to="/projects/$project/objects"
              params={{ project }}
              search={{ object: r.key }}
              className="flex items-center gap-3 px-5 py-2.5 type-body hover:bg-hover max-sm:flex-col max-sm:items-start max-sm:gap-0.5"
            >
              <span className="w-40 shrink-0 text-secondary max-sm:w-auto" translate="no">
                {r.kind}
              </span>
              <span className="min-w-0 flex-1 truncate font-mono text-xs max-sm:max-w-full" translate="no">
                {r.name}
              </span>
            </Link>
          </li>
        ))}
      </ul>
    </details>
  )
}
