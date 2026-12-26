import { Link } from "@tanstack/react-router"
import { useId, type ReactNode } from "react"
import ArrowCounterClockwiseIcon from "~icons/ph/arrow-counter-clockwise"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretRightIcon from "~icons/ph/caret-right"
import GlobeIcon from "~icons/ph/globe"

import type { Schemas } from "@/api/client"
import { DnsBlock } from "@/components/domain-setup"
import { useDraft } from "@/components/plan/draft"
import { useAddressState } from "@/components/route-trace"
import { StatusDot } from "@/components/status"
import { useT, type Translate } from "@/i18n"
import { createdKey, entrance } from "@/lib/created"
import { serviceLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { domainPlace, needsDns, type DomainEntry } from "@/model/domains"
import { stagedSettings, type DomainEdit, type stagedDomains } from "@/model/draft"
import type { UptimeState } from "@/model/uptime"
import {
  endpointsOf,
  routesOf,
  type Endpoint,
  type Network,
  type PublicRoute,
  type Service,
} from "@/model/service"
import { waitingWords } from "@/routes/service/addresses"
import type { DomainState } from "@/routes/service/domain-states"
import { Button } from "@zeabur-oss/design-system/components/button"

type RowProps = DomainState & {
  entry: DomainEntry
  /** All of the list, to tell two routes of one host apart. */
  entries: DomainEntry[]
  project: string
  service: Service
  network: Network
  staged: ReturnType<typeof stagedDomains>
  suffixes?: string[]
}

/** A domain, or an Ingress's rules for any host: its state and settings in words, and the DNS
 * record while it needs one. The row opens the domain's page. */
export function DomainRow(props: RowProps) {
  const { entry, staged } = props
  const edit = entry.host ? staged.edits.get(entry.key) : undefined
  return edit ? <PendingDomain edit={edit} /> : <SettledRow {...props} />
}

function SettledRow(props: RowProps) {
  const { service, route, waiting, loading, dnsOpen, onDns } = props
  const { host } = props.entry
  const t = useT()
  const id = useId()
  const { ref, said } = useAddressState(route, waitingWords(t, waiting, service.name))
  const state = said ?? { health: "idle" as const, text: loading ? t("domain.checking") : null }
  const dns = dnsToShow(props)
  return (
    <li
      ref={ref}
      className={cn("min-w-0", host && entrance(createdKey.domain(host)))}
      data-host={host}
    >
      <div className="relative flex min-h-14 min-w-0 items-center gap-3 px-4 py-2.5 transition-colors hover:bg-v2-surface-hover">
        <StatusDot health={props.uptime === "down" ? "fail" : state.health} />
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <DomainLink {...props} />
          <p className="flex flex-wrap gap-x-3 text-xs text-secondary">
            <span role="status">{state.text}</span>
            <Marks {...props} />
          </p>
        </div>
        {dns ? <DnsToggle host={host} open={dnsOpen} onDns={onDns} controls={id} /> : null}
        <CaretRightIcon aria-hidden="true" className="size-4 shrink-0 text-secondary" />
      </div>
      {dns && dnsOpen ? <Dns {...props} id={id} check={dns} /> : null}
    </li>
  )
}

/** Opens the page of the domain. The whole row is its target. */
function DomainLink({ entry, entries, project, service }: RowProps) {
  const t = useT()
  return (
    <Link
      {...serviceLink(project, service, { tab: "networking", ...domainPlace(entry, entries) })}
      className="text-sm font-medium wrap-anywhere text-main after:absolute after:inset-0"
      translate={entry.host ? "no" : undefined}
    >
      {entry.host ?? t("net.anyHost")}
    </Link>
  )
}

/** The check of a domain whose DNS record is to be set up, or whose block is open to say that the
 * record was found. */
function dnsToShow({ entry, route, dnsOpen }: RowProps) {
  const check = route?.domain
  return entry.host && check && (needsDns(check) || dnsOpen) ? check : undefined
}

function DnsToggle({
  host,
  open,
  onDns,
  controls,
}: {
  host?: string
  open: boolean
  onDns: (open: boolean) => void
  controls: string
}) {
  const t = useT()
  return (
    <Button
      variant="ghost"
      size="sm"
      className="relative"
      aria-expanded={open}
      aria-controls={open ? controls : undefined}
      onClick={() => onDns(!open)}
    >
      {t("domain.setUp")}
      <span className="sr-only"> {host}</span>
      <CaretDownIcon
        aria-hidden="true"
        data-icon="inline-end"
        className={cn("motion-safe:transition-transform max-sm:hidden", open && "rotate-180")}
      />
    </Button>
  )
}

function Dns({
  id,
  entry: { host = "" },
  check,
  suffixes,
  checked,
  checking,
  onCheck,
}: RowProps & { id: string; check: Schemas.DomainCheck }) {
  return (
    <div className="px-4 pb-4 sm:pl-9">
      <DnsBlock
        id={id}
        host={host}
        check={check}
        suffixes={suffixes}
        checked={checked}
        checking={checking}
        onCheck={() => onCheck(host)}
      />
    </div>
  )
}

/** What is set for the domain, in words. */
function settingWords(
  t: Translate,
  host: string | undefined,
  owner: Schemas.Route | undefined,
  uptime: UptimeState | undefined,
) {
  return [
    { on: owner?.redirects?.some((r) => r.host === host), word: t("domainAccess.redirects") },
    { on: owner?.errorPages, word: t("domainPages.withErrorPages") },
    { on: owner?.basicAuth, word: t("domainAccess.protected") },
    { on: owner?.ipAllow, word: t("domainAccess.allowed") },
    { on: uptime && uptime !== "down", word: t("uptime.on") },
  ].flatMap(({ on, word }) => (on ? [word] : []))
}

/** What is set for the domain, after its state. */
function Marks({ entry, service, network, uptime }: RowProps) {
  const t = useT()
  const changed = stagedSettings(useDraft()?.changes ?? [], entry.ingress, entry.host).length > 0
  const owner = routesOf(network, service).find((r) => r.name === entry.ingress)
  const set = settingWords(t, entry.host, owner, uptime)
  return (
    <>
      {changed ? <span className="text-warn-strong">{t("vars.state.changed")}</span> : null}
      <Attention entry={entry} owner={owner} uptime={uptime} />
      {set.length > 0 ? <span className="text-secondary">{set.join(t("common.dot"))}</span> : null}
      <Targets entry={entry} endpoints={endpointsOf(network, service)} />
    </>
  )
}

/** What about the domain someone should know: maintenance, a failing check, no HTTPS. */
function Attention({
  entry: { host, https },
  owner,
  uptime,
}: {
  entry: DomainEntry
  owner?: Schemas.Route
  uptime?: UptimeState
}) {
  const t = useT()
  if (!host) return null
  return (
    <>
      {owner?.maintenance?.includes(host) ? (
        <span className="text-warn-strong" data-testid="in-maintenance">
          {t("domainPages.inMaintenance")}
        </span>
      ) : null}
      {uptime === "down" ? <span className="text-fail-strong">{t("uptime.failing")}</span> : null}
      {https === false ? <span className="text-warn-strong">{t("net.noHttps")}</span> : null}
    </>
  )
}

/** Where the domain sends requests, where it is not all to the service's only port. */
export function Targets({ entry, endpoints }: { entry: DomainEntry; endpoints: Endpoint[] }) {
  const t = useT()
  const [only, ...more] = entry.paths
  const whole = only && more.length === 0 && (only.path ?? "/") === "/" && isPrefix(only)
  const ports = endpoints.reduce((sum, e) => sum + e.ports.length, 0)
  if (whole && ports < 2) return null
  if (whole) return <span className="text-secondary">{portWords(t, endpoints, only)}</span>
  return entry.paths.map((route, i) => (
    <span key={`${route.path ?? ""}/${route.backend}/${i}`} className="text-secondary">
      <PathName route={route} /> → {portWords(t, endpoints, route)}
    </span>
  ))
}

const isPrefix = (route: PublicRoute) => (route.pathType ?? "Prefix") === "Prefix"

function PathName({ route }: { route: PublicRoute }) {
  const t = useT()
  if (route.path === undefined && route.pathType === undefined) return t("net.defaultBackend")
  return (
    <span className="font-mono" translate="no">
      {route.path ?? "/"}
      {isPrefix(route) ? "" : ` (${route.pathType})`}
    </span>
  )
}

/** The Service port a route names, as a number. */
function portWords(t: Translate, endpoints: Endpoint[], route: PublicRoute): string {
  if (!route.port) return t("net.anyPort")
  const named = endpoints
    .find((e) => e.name === route.backend)
    ?.ports.find((p) => p.name === route.port)
  return t("net.port", named ? String(named.port) : route.port)
}

/** A host the draft adds, renames or removes. */
export function PendingDomain({ edit }: { edit: DomainEdit }) {
  return (
    <PendingRow change={edit}>
      {edit.op === "renameDomain" ? (
        <PendingHost host={edit.to} was={edit.from} state="changed" />
      ) : (
        <PendingHost host={edit.hostname} state={edit.op === "addDomain" ? "added" : "removed"} />
      )}
    </PendingRow>
  )
}

function PendingRow({ change, children }: { change: Schemas.Change; children: ReactNode }) {
  const draft = useDraft()
  return (
    <li className="flex min-h-14 min-w-0 items-center justify-between gap-3 px-4 py-2.5">
      {children}
      <UndoButton onUndo={() => draft?.unstage([change])} />
    </li>
  )
}

/** Takes staged changes back out of the draft. */
export function UndoButton({ onUndo, of }: { onUndo: () => void; of?: string }) {
  const t = useT()
  return (
    <Button variant="ghost" size="sm" onClick={onUndo}>
      <ArrowCounterClockwiseIcon aria-hidden="true" data-icon="inline-start" />
      {t("vars.undo")}
      {of ? <span className="sr-only"> {of}</span> : null}
    </Button>
  )
}

const pendingLook = {
  added: { word: "vars.state.added", tone: "text-ok-strong" },
  changed: { word: "vars.state.changed", tone: "text-warn-strong" },
  removed: { word: "vars.state.removed", tone: "text-fail-strong" },
} as const

function PendingHost({
  host,
  was,
  state,
}: {
  host: string
  was?: string
  state: keyof typeof pendingLook
}) {
  const t = useT()
  const { word, tone } = pendingLook[state]
  return (
    <span className="flex min-w-0 items-center gap-1.5 text-sm">
      <GlobeIcon className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
      <span
        className={cn("truncate font-medium", state === "removed" && "text-secondary line-through")}
        title={was ? `${was} → ${host}` : host}
        translate="no"
      >
        {host}
      </span>
      <span className={cn("shrink-0 type-meta", tone)}>{t(word)}</span>
    </span>
  )
}
