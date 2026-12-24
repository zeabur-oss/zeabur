import { lazy, Suspense, useState, type ReactNode } from "react"
import PlusIcon from "~icons/ph/plus"
import WarningIcon from "~icons/ph/warning"
import XIcon from "~icons/ph/x"

import type { Schemas } from "@/api/client"
import { CopyButton } from "@/components/bits"
import { GateTip, useGate, type Gate } from "@/components/gate"
import type { usePlanner } from "@/components/plan/planner"
import { useT } from "@/i18n"
import { addressRows, isOutside, outside, type AddressRow } from "@/model/port-addresses"
import { isOpened } from "@/model/public-ports"
import type { Endpoint, OpenedPort, Service } from "@/model/service"
import { Group } from "@/routes/service/group"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { Button } from "@zeabur-oss/design-system/components/button"

const OpenPort = lazy(() => import("@/routes/service/open-port"))

type Port = Schemas.Port
type Close = (opens: OpenedPort) => void

/** The addresses other services use, and the ports open to the internet. */
export function ServiceAddresses({
  project,
  service,
  endpoints,
  plan,
  refused,
  empty,
}: {
  project: string
  service: Service
  endpoints: Endpoint[]
  plan: ReturnType<typeof usePlanner>["plan"]
  refused: ReactNode
  empty: ReactNode
}) {
  const t = useT()
  const gate = useGate(project, "changeDomains")
  const [opening, setOpening] = useState(false)
  // A Service that only opens a port of another one adds no private address of its own.
  const inside = endpoints.filter((e) => !e.opens)
  const open = endpoints.filter(outside)
  const openable = endpoints.filter((e) => !outside(e) && e.clusterIP !== "None")
  const workload = { kind: service.kind, name: service.name }
  const managed = !!service.provenance.tool
  const close = ({ service: from, port }: OpenedPort) =>
    plan({
      title: t("ports.closeTitle", port, service.name),
      service: workload,
      changes: [{ op: "publicPort", workload, service: from, port, remove: true }],
    })
  return (
    <>
      <div className="flex min-w-0 flex-col gap-3">
        {refused}
        {endpoints.length === 0 && empty === null ? null : (
          <Group
            id="net-services"
            title={t("addr.title")}
            action={
              <GateTip gate={gate}>
                <Button
                  variant="ghost"
                  size="xs"
                  className="-my-1"
                  disabled={openable.length === 0 || managed}
                  onClick={() => setOpening(true)}
                >
                  <PlusIcon aria-hidden="true" data-icon="inline-start" />
                  {t("ports.open")}
                </Button>
              </GateTip>
            }
          >
            {endpoints.length === 0 ? (
              empty
            ) : (
              <ul className="divide-y divide-main">
                {inside.flatMap((e) =>
                  e.ports.map((p) => (
                    <PortRows
                      key={`${e.name}/${p.port}/${p.protocol}`}
                      endpoint={e}
                      port={p}
                      outside={false}
                    />
                  )),
                )}
              </ul>
            )}
          </Group>
        )}
      </div>
      {open.length > 0 ? (
        <Group id="net-open" title={t("addr.openTitle")}>
          <ul className="divide-y divide-main">
            {open.map((e) => (
              <OpenService
                key={e.name}
                endpoint={e}
                database={!!service.dataStore}
                onClose={managed ? undefined : close}
                gate={gate}
              />
            ))}
          </ul>
        </Group>
      ) : null}
      {opening ? (
        <Suspense fallback={null}>
          <OpenPort
            project={project}
            service={service}
            endpoints={openable}
            open={endpoints.filter(isOpened)}
            onClose={() => setOpening(false)}
          />
        </Suspense>
      ) : null}
    </>
  )
}

/** A Service people outside the cluster can connect to, with the addresses that lead to it. */
function OpenService({
  endpoint: e,
  database,
  onClose,
  gate,
}: {
  endpoint: Endpoint
  database: boolean
  onClose: Close | undefined
  gate: Gate
}) {
  const t = useT()
  return (
    <li className="flex min-w-0 flex-col">
      <div className="flex min-w-0 items-center gap-3 px-4 pt-3.5">
        <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-3 gap-y-1">
          <span className="truncate text-sm font-medium text-main" translate="no">
            {e.name}
          </span>
          {database ? (
            <Badge variant="fail">
              <WarningIcon aria-hidden="true" data-icon="inline-start" />
              {t("ports.databaseOpen")}
            </Badge>
          ) : null}
          {e.opens ? (
            <span className="type-body text-secondary" translate="no">
              {t("addr.opens", `${e.opens.service}:${e.opens.port}`)}
            </span>
          ) : null}
        </div>
        {e.opens && onClose ? <CloseButton endpoint={e} onClose={onClose} gate={gate} /> : null}
      </div>
      <ul>
        {e.ports.map((p) => (
          <PortRows key={`${p.port}/${p.protocol}`} endpoint={e} port={p} outside />
        ))}
      </ul>
      {e.ports.some((p) => p.nodePort) ? (
        <p className="px-4 pb-3.5 type-body text-secondary">{t("addr.nodeHint")}</p>
      ) : null}
    </li>
  )
}

function CloseButton({
  endpoint: e,
  onClose,
  gate,
}: {
  endpoint: Endpoint
  onClose: Close
  gate: Gate
}) {
  const t = useT()
  const opens = e.opens
  if (!opens) return null
  return (
    <GateTip gate={gate}>
      <Button
        variant="ghost"
        size="xs"
        onClick={() => onClose(opens)}
        aria-label={t("ports.close", e.ports[0]?.port ?? opens.port)}
      >
        <XIcon aria-hidden="true" data-icon="inline-start" />
        {t("ports.closeShort")}
      </Button>
    </GateTip>
  )
}

/** The addresses of one port, a row each: the ones inside the cluster, or the ones outside. */
function PortRows({
  endpoint: e,
  port: p,
  outside: wanted,
}: {
  endpoint: Endpoint
  port: Port
  outside: boolean
}) {
  const forwards = p.targetPort && p.targetPort !== String(p.port) ? ` → ${p.targetPort}` : ""
  return addressRows(e, p)
    .filter((row) => isOutside(row.kind) === wanted)
    .map((row) => (
      <AddressLines key={row.kind} row={row} port={`${p.port}/${p.protocol}${forwards}`} />
    ))
}

/** One kind of address of a port with who can use it, or what stands in while it has none. */
function AddressLines({ row, port }: { row: AddressRow; port: string }) {
  const t = useT()
  return (
    <li className="flex min-w-0 flex-col gap-0.5 px-4 py-3">
      {row.pending ? (
        <span className="text-sm text-main">{t(row.pending.message, row.pending.port)}</span>
      ) : (
        row.addresses.map((address) => (
          <span key={address} className="flex min-w-0 items-center justify-between gap-3">
            <code className="min-w-0 font-mono text-sm wrap-anywhere text-main" translate="no">
              {address}
            </code>
            <CopyButton value={address} of={address} />
          </span>
        ))
      )}
      <span className="flex flex-wrap gap-x-3 type-body text-secondary">
        {t(`addr.${row.kind}`)}
        <span className="text-tertiary" translate="no">
          {port}
        </span>
      </span>
    </li>
  )
}
