import { lazy, Suspense, useState, type ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"
import WarningIcon from "~icons/ph/warning"
import XIcon from "~icons/ph/x"

import type { Schemas } from "@/api/client"
import { CopyButton } from "@/components/bits"
import { GateTip, useGate, type Gate } from "@/components/gate"
import type { usePlanner } from "@/components/plan/planner"
import { useT } from "@/i18n"
import { addressRows, isOutside, reachableOutside, type AddressRow } from "@/model/port-addresses"
import { isOpened, portName } from "@/model/public-ports"
import type { Endpoint, OpenedPort, Service } from "@/model/service"

import { Badge } from "@zeabur-oss/design-system/components/badge"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card, CardBody } from "@zeabur-oss/design-system/components/card"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Section } from "@zeabur-oss/design-system/components/section"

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
  const open = endpoints.filter(reachableOutside)
  const openable = endpoints.filter((e) => !reachableOutside(e) && e.clusterIP !== "None")
  const workload = { kind: service.kind, name: service.name }
  const managed = !!service.provenance.tool
  const close = ({ service: from, port, protocol }: OpenedPort) =>
    plan({
      title: t("ports.closeTitle", portName(port, protocol), service.name),
      service: workload,
      changes: [{ op: "publicPort", workload, service: from, port, protocol, remove: true }],
    })
  return (
    <>
      <div className="flex min-w-0 flex-col gap-3">
        {refused}
        {endpoints.length === 0 && empty === null ? null : (
          <Section
            id="net-services"
            title={t("addr.title")}
            action={
              <GateTip gate={gate}>
                <Button
                  variant="secondary"
                  disabled={openable.length === 0 || managed}
                  onClick={() => setOpening(true)}
                >
                  {t("ports.open")}
                  <CaretRightIcon aria-hidden="true" />
                </Button>
              </GateTip>
            }
          >
            <Card>
              {endpoints.length === 0 ? (
                empty
              ) : (
                <ul className="divide-y divide-rule">
                  {inside.flatMap((e) =>
                    e.ports.map((p) => (
                      <PortRows
                        key={`${e.name}/${p.port}/${p.transport}`}
                        endpoint={e}
                        port={p}
                        outside={false}
                      />
                    )),
                  )}
                </ul>
              )}
            </Card>
          </Section>
        )}
      </div>
      {open.length > 0 ? (
        <Section id="net-open" title={t("addr.openTitle")}>
          <Card>
            <ul className="divide-y divide-rule">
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
          </Card>
        </Section>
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
      <ListRow
        as="div"
        title={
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
                {t("addr.opens", `${e.opens.service}:${portName(e.opens.port, e.opens.protocol)}`)}
              </span>
            ) : null}
          </div>
        }
        actions={
          e.opens && onClose ? <CloseButton endpoint={e} onClose={onClose} gate={gate} /> : null
        }
      />
      <ul>
        {e.ports.map((p) => (
          <PortRows key={`${p.port}/${p.transport}`} endpoint={e} port={p} outside />
        ))}
      </ul>
      {e.ports.some((p) => p.nodePort) ? (
        <CardBody>
          <p className="type-meta text-secondary">{t("addr.nodeHint")}</p>
        </CardBody>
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
        variant="secondary-destructive"
        onClick={() => onClose(opens)}
        aria-label={t("ports.close", portName(e.ports[0]?.port ?? opens.port, opens.protocol))}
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
  // The address already ends in the port, so only another protocol than TCP is worth a word.
  const protocol = p.transport === "TCP" ? undefined : p.transport
  return addressRows(e, p)
    .filter((row) => isOutside(row.kind) === wanted)
    .map((row) => <AddressLines key={row.kind} row={row} protocol={protocol} />)
}

/** One kind of address of a port with who can use it, or what stands in while it has none. */
function AddressLines({ row, protocol }: { row: AddressRow; protocol?: string }) {
  const t = useT()
  const who = (
    <>
      {t(`addr.${row.kind}`)}
      {protocol ? <span className="ml-3 text-tertiary">{protocol}</span> : null}
    </>
  )
  if (row.pending)
    return <ListRow title={t(row.pending.message, row.pending.port)} description={who} />
  return row.addresses.map((address) => (
    <ListRow
      key={address}
      title={
        <span className="type-mono" translate="no">
          {address}
        </span>
      }
      description={who}
      actions={<CopyButton value={address} of={address} />}
    />
  ))
}
