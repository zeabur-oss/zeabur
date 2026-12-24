import { lazy, Suspense, useId, useState, type ReactNode } from "react"
import ArrowBendUpRightIcon from "~icons/ph/arrow-bend-up-right"
import ArrowCounterClockwiseIcon from "~icons/ph/arrow-counter-clockwise"
import ArrowUpRightIcon from "~icons/ph/arrow-up-right"
import CaretDownIcon from "~icons/ph/caret-down"
import CertificateIcon from "~icons/ph/certificate"
import CopyIcon from "~icons/ph/copy"
import DotsThreeIcon from "~icons/ph/dots-three"
import GlobeIcon from "~icons/ph/globe"
import HeartbeatIcon from "~icons/ph/heartbeat"
import HardHatIcon from "~icons/ph/hard-hat"
import ListMagnifyingGlassIcon from "~icons/ph/list-magnifying-glass"
import LockKeyIcon from "~icons/ph/lock-key"
import PencilSimpleIcon from "~icons/ph/pencil-simple"
import PlugsConnectedIcon from "~icons/ph/plugs-connected"
import TrashIcon from "~icons/ph/trash"

import type { Schemas } from "@/api/client"
import { CertificateNote, DnsBlock, DomainTrouble } from "@/components/domain-setup"
import { useGateReason, type Gate } from "@/components/gate"
import { useDraft } from "@/components/plan/draft"
import type { PlanAsk } from "@/components/plan/planner"
import { useAddressState } from "@/components/route-trace"
import { StatusDot } from "@/components/status"
import { useSentence, useT, type Translate } from "@/i18n"
import { copyText } from "@/lib/copy"
import { createdKey, entrance } from "@/lib/created"
import { cn } from "@/lib/utils"
import { isGateway, needsDns, servedByTraefik, withAccess, type DomainEntry } from "@/model/domains"
import { stagedSettings, type stagedDomains } from "@/model/draft"
import type { Overview } from "@/model/overview"
import type { UptimeState } from "@/model/uptime"
import {
  endpointsOf,
  hostUrl,
  routesOf,
  type Endpoint,
  type Health,
  type Network,
  type PublicRoute,
  type Service,
} from "@/model/service"
import { HostDialog } from "@/routes/service/domain-form"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Menu,
  MenuContent,
  MenuItem,
  MenuLabel,
  MenuSeparator,
  MenuTrigger,
} from "@zeabur-oss/design-system/components/menu"

const DomainAccess = lazy(() => import("@/routes/service/domain-access"))
const IngressAccess = lazy(() => import("@/routes/service/ingress-access"))
const DomainPages = lazy(() => import("@/routes/service/domain-pages"))
const DomainUptime = lazy(() => import("@/routes/service/domain-uptime"))
const DomainCertificate = lazy(() => import("@/routes/service/domain-certificate"))

type Check = NonNullable<Schemas.RouteTraceView["domain"]>

interface RowProps {
  entry: DomainEntry
  project: string
  service: Service
  network: Network
  staged: ReturnType<typeof stagedDomains>
  gate: Gate
  plan: (ask: PlanAsk) => boolean
  /** What a typed host will need. */
  hint: (host: string) => ReactNode
  suffixes?: string[]
  /** The way to this domain, once it is read. */
  route?: Schemas.RouteTraceView
  waiting: ReturnType<Overview["waiting"]["get"]>
  /** What the domain's uptime check says, when it has one. */
  uptime?: UptimeState
  loading: boolean
  /** The person asked for a check, and it answered. */
  checked: boolean
  checking: boolean
  onCheck: (host: string) => void
  dnsOpen: boolean
  onDns: (open: boolean) => void
}

/** A domain, or an Ingress's rules for any host: its state in words, one next step, and its
 * settings in the ⋯ menu. */
export function DomainRow(props: RowProps) {
  const { entry, service, network, staged, plan, hint } = props
  const t = useT()
  const draft = useDraft()
  const [renaming, setRenaming] = useState(false)
  const { host } = entry
  const owner = routesOf(network, service).find((r) => r.name === entry.ingress)
  const edit = host ? staged.edits.get(entry.key) : undefined
  const pending = edit
    ? [edit]
    : host
      ? stagedSettings(draft?.changes ?? [], entry.ingress, host)
      : []
  const [change] = pending
  if (change)
    return (
      <PendingRow changes={pending}>
        <PendingEdit edit={change} host={host ?? ""} />
      </PendingRow>
    )
  const ref: Schemas.RouteRef = {
    kind: (owner?.origin.kind ?? "Ingress") as Schemas.RouteKind,
    name: entry.ingress,
  }
  const workload = { kind: service.kind, name: service.name }
  return (
    <>
      <SettledRow
        {...props}
        owner={owner}
        onRename={() => setRenaming(true)}
        onRemove={(hostname) =>
          plan({
            title: t("title.removeDomain", hostname),
            service: workload,
            changes: [{ op: "removeDomain", route: ref, hostname }],
          })
        }
      />
      {renaming && host ? (
        <HostDialog
          value={host}
          hint={hint}
          onCancel={() => setRenaming(false)}
          onReview={(to) => {
            plan({
              title: t("title.renameDomain", host, to),
              service: workload,
              changes: [{ op: "renameDomain", route: ref, from: host, to }],
            })
            setRenaming(false)
          }}
        />
      ) : null}
    </>
  )
}

type SettledProps = RowProps & {
  owner?: Schemas.Route
  onRename: () => void
  onRemove: (host: string) => void
}

function SettledRow(props: SettledProps) {
  const { host } = props.entry
  const t = useT()
  const id = useId()
  const check = props.route?.domain ?? undefined
  const waiting = waitingWords(t, props.waiting, props.service.name)
  const { ref, said } = useAddressState(props.route, waiting)
  return (
    <li
      ref={ref}
      className={cn("min-w-0", host && entrance(createdKey.domain(host)))}
      data-host={host}
    >
      <div className="flex min-h-14 min-w-0 items-center gap-3 px-4 py-2.5">
        <StatusDot health={said?.health ?? "idle"} />
        <About {...props} words={said?.text} reachable={said?.health === "ok"} check={check} />
        <div className="flex shrink-0 items-center gap-1">
          <NextStep {...props} check={check} health={said?.health} controls={id} />
          <RowMenu {...props} check={check} />
        </div>
      </div>
      <UnderRow {...props} id={id} check={check} />
    </li>
  )
}

/** Under a domain's line: what is wrong with it, and its DNS record while the block is open. */
function UnderRow({
  id,
  entry: { host },
  check,
  suffixes,
  checked,
  checking,
  onCheck,
  dnsOpen,
}: SettledProps & { id: string; check?: Check }) {
  if (!check || !host) return null
  return (
    <>
      <DomainTrouble check={check} />
      {dnsOpen ? (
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
      ) : null}
    </>
  )
}

/** The address, its state, and what is set for it. */
function About(props: SettledProps & { words?: string; reachable: boolean; check?: Check }) {
  const { entry, owner, service, network, route, waiting, loading, words, reachable, check } = props
  const t = useT()
  return (
    <div className="flex min-w-0 flex-1 flex-col gap-0.5">
      <HostLink entry={entry} />
      <p className="text-xs text-secondary">
        <span role="status">{words ?? (loading ? t("domain.checking") : null)}</span>
        {reachable ? <CertificateNote certificate={check?.certificate} /> : null}
        <Marks
          entry={entry}
          owner={owner}
          uptime={props.uptime}
          endpoints={endpointsOf(network, service)}
        />
      </p>
      <FailedHop route={waiting ? undefined : route} />
    </div>
  )
}

function HostLink({ entry: { host, https } }: { entry: DomainEntry }) {
  const t = useT()
  const name = "min-w-0 text-sm font-medium wrap-anywhere text-main"
  if (!host) return <span className={name}>{t("net.anyHost")}</span>
  if (host.includes("*"))
    return (
      <span className={name} translate="no">
        {host}
      </span>
    )
  return (
    <a
      href={hostUrl({ host, https })}
      target="_blank"
      rel="noreferrer noopener"
      className={cn(name, "w-fit hover:underline")}
      translate="no"
    >
      {host}
      <span className="sr-only"> {t("common.newTab")}</span>
    </a>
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
function Marks({
  entry,
  owner,
  uptime,
  endpoints,
}: {
  entry: DomainEntry
  owner?: Schemas.Route
  uptime?: UptimeState
  endpoints: Endpoint[]
}) {
  const t = useT()
  const { host, https } = entry
  const set = settingWords(t, host, owner, uptime)
  return (
    <>
      {host && owner?.maintenance?.includes(host) ? (
        <span className="ml-3 text-warn-strong" data-testid="in-maintenance">
          {t("domainPages.inMaintenance")}
        </span>
      ) : null}
      {uptime === "down" ? (
        <span className="ml-3 text-fail-strong">{t("uptime.failing")}</span>
      ) : null}
      {host && https === false ? (
        <span className="ml-3 text-warn-strong">{t("net.noHttps")}</span>
      ) : null}
      {set.length > 0 ? (
        <span className="ml-3 text-tertiary">{set.join(t("common.dot"))}</span>
      ) : null}
      <Targets entry={entry} endpoints={endpoints} />
    </>
  )
}

/** Why the domain is not reachable: the first check on the way that failed. */
function FailedHop({ route }: { route?: Schemas.RouteTraceView }) {
  const write = useSentence()
  const hop = route?.hops.find((h) => h.status === "failed" && h.step !== "certificate")
  return hop ? <p className="text-xs text-secondary">{write(hop.message)}</p> : null
}

/** Where the domain sends requests, where it is not all to the service's only port. */
function Targets({ entry, endpoints }: { entry: DomainEntry; endpoints: Endpoint[] }) {
  const t = useT()
  const [only, ...more] = entry.paths
  const whole = only && more.length === 0 && (only.path ?? "/") === "/" && isPrefix(only)
  const ports = endpoints.reduce((sum, e) => sum + e.ports.length, 0)
  if (whole && ports < 2) return null
  if (whole) return <span className="ml-3 text-tertiary">{portWords(t, endpoints, only)}</span>
  return entry.paths.map((route, i) => (
    <span
      key={`${route.path ?? ""}/${route.backend}/${i}`}
      className="ml-3 inline-block text-tertiary"
    >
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

/** One next step: the DNS record while the domain does not point here, the site once it is
 * reachable, else another check. */
function NextStep(props: SettledProps & { check?: Check; health?: Health; controls: string }) {
  const { entry, check, route, dnsOpen, health } = props
  if (!entry.host || !route) return null
  if (check && (needsDns(check) || dnsOpen)) return <DnsToggle {...props} check={check} />
  if (health === "progress") return null
  if (health === "ok" && !entry.host.includes("*"))
    return <OpenSite host={entry.host} https={entry.https} />
  return <CheckConnection {...props} host={entry.host} />
}

function OpenSite({ host, https }: { host: string; https?: boolean }) {
  const t = useT()
  return (
    <Button
      variant="ghost"
      size="icon-sm"
      aria-label={t("net.open", host)}
      nativeButton={false}
      render={
        <a href={hostUrl({ host, https })} target="_blank" rel="noreferrer noopener">
          <ArrowUpRightIcon aria-hidden="true" />
        </a>
      }
    />
  )
}

function CheckConnection({
  host,
  checking,
  onCheck,
}: Pick<RowProps, "checking" | "onCheck"> & { host: string }) {
  const t = useT()
  return (
    <Button variant="ghost" size="sm" disabled={checking} onClick={() => onCheck(host)}>
      {checking ? t("domain.checking") : t("net.checkConnection")}
      <span className="sr-only"> {host}</span>
    </Button>
  )
}

function DnsToggle({
  entry,
  check,
  controls,
  dnsOpen,
  onDns,
}: Pick<RowProps, "entry" | "dnsOpen" | "onDns"> & { check: Check; controls: string }) {
  const t = useT()
  return (
    <Button
      variant="ghost"
      size="sm"
      aria-expanded={dnsOpen}
      aria-controls={dnsOpen ? controls : undefined}
      onClick={() => onDns(!dnsOpen)}
    >
      {needsDns(check) ? t("domain.setUp") : t("domain.record")}
      <span className="sr-only"> {entry.host}</span>
      <CaretDownIcon
        aria-hidden="true"
        data-icon="inline-end"
        className={cn("motion-safe:transition-transform max-sm:hidden", dnsOpen && "rotate-180")}
      />
    </Button>
  )
}

type Panel = "uptime" | "certificate" | "redirect" | "pages" | "access"

function RowMenu(props: SettledProps & { check?: Check }) {
  const { entry, owner } = props
  const t = useT()
  const [panel, setPanel] = useState<Panel>()
  const { host } = entry
  if (!host && !onTraefik(owner)) return null
  return (
    <>
      <Menu>
        <MenuTrigger
          render={
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label={t("net.actionsFor", host ?? t("net.anyHost"))}
              data-testid="domain-menu"
            />
          }
        >
          <DotsThreeIcon aria-hidden="true" />
        </MenuTrigger>
        <MenuContent className="max-w-80">
          <MenuItems {...props} onPanel={setPanel} />
        </MenuContent>
      </Menu>
      {panel && owner ? (
        <Suspense fallback={null}>
          <SettingsPanel
            {...props}
            panel={panel}
            route={owner}
            onClose={() => setPanel(undefined)}
          />
        </Suspense>
      ) : null}
    </>
  )
}

function SettingsPanel({
  panel,
  entry: { host, https },
  ...rest
}: Pick<RowProps, "entry" | "project" | "service" | "plan"> & {
  panel: Panel
  route: Schemas.Route
  onClose: () => void
}) {
  const { project, service, plan, route, onClose } = rest
  const drawer = { project, service, plan, route, onClose }
  if (panel === "access") return <IngressAccess {...drawer} />
  if (!host) return null
  if (panel === "uptime")
    return <DomainUptime project={project} host={host} https={https} onClose={onClose} />
  if (panel === "certificate") return <DomainCertificate {...drawer} host={host} />
  if (panel === "redirect") return <DomainAccess {...drawer} host={host} />
  return <DomainPages {...drawer} host={host} traefik={onTraefik(route)} />
}

/** Whether Traefik serves the route as an Ingress, whose password and allow list it can set. */
const onTraefik = (owner?: Schemas.Route) =>
  owner !== undefined && !isGateway(owner) && servedByTraefik(owner)

type ItemsProps = SettledProps & { check?: Check; onPanel: (panel: Panel) => void }

function MenuItems(props: ItemsProps) {
  const { entry, owner, service, gate, onPanel } = props
  const t = useT()
  const tool = service.provenance.tool
  const closed = useGateReason()(gate)
  const reason = tool ? t("ops.managedEdit", tool) : closed
  const disabled = reason !== undefined
  return (
    <>
      {entry.host ? <AddressItems {...props} host={entry.host} /> : null}
      {reason ? <MenuLabel>{reason}</MenuLabel> : null}
      {entry.host ? <HostItems {...props} disabled={disabled} /> : null}
      {onTraefik(owner) ? (
        <MenuItem
          disabled={disabled}
          data-testid="ingress-access"
          onClick={() => onPanel("access")}
        >
          <LockKeyIcon aria-hidden="true" />
          {t("ingressAccess.heading")}
        </MenuItem>
      ) : null}
      {entry.host ? <RemoveItem {...props} host={entry.host} disabled={disabled} /> : null}
    </>
  )
}

/** What anyone can do with the address. */
function AddressItems(props: ItemsProps & { host: string }) {
  const { host, route, check, checking, onCheck, onDns, onPanel } = props
  const t = useT()
  return (
    <>
      <MenuItem onClick={() => void copyText(host)}>
        <CopyIcon aria-hidden="true" />
        {t("net.menu.copy")}
      </MenuItem>
      <MenuItem disabled={checking || !route} onClick={() => onCheck(host)}>
        <PlugsConnectedIcon aria-hidden="true" />
        {t("net.checkConnection")}
      </MenuItem>
      {check?.dns === "pointsHere" && !check.shared ? (
        <MenuItem onClick={() => onDns(true)}>
          <ListMagnifyingGlassIcon aria-hidden="true" />
          {t("domain.record")}
        </MenuItem>
      ) : null}
      {host.includes("*") ? null : (
        <MenuItem data-testid="domain-uptime" onClick={() => onPanel("uptime")}>
          <HeartbeatIcon aria-hidden="true" />
          {t("net.menu.uptime")}
        </MenuItem>
      )}
      <MenuSeparator />
    </>
  )
}

function HostItems({ owner, disabled, onRename, onPanel }: ItemsProps & { disabled: boolean }) {
  const t = useT()
  return (
    <>
      <MenuItem disabled={disabled} onClick={onRename}>
        <PencilSimpleIcon aria-hidden="true" />
        {t("net.menu.edit")}
      </MenuItem>
      <CertificateItem owner={owner} disabled={disabled} onPanel={onPanel} />
      {withAccess(owner) ? (
        <MenuItem
          disabled={disabled}
          data-testid="domain-access"
          onClick={() => onPanel("redirect")}
        >
          <ArrowBendUpRightIcon aria-hidden="true" />
          {t("net.menu.redirect")}
        </MenuItem>
      ) : null}
      <MenuItem
        disabled={disabled || !owner}
        data-testid="domain-pages"
        onClick={() => onPanel("pages")}
      >
        <HardHatIcon aria-hidden="true" />
        {t("net.menu.pages")}
      </MenuItem>
    </>
  )
}

/** Names the route it also deletes, when the domain is all the route has. */
function RemoveItem({
  host,
  owner,
  disabled,
  onRemove,
}: Pick<SettledProps, "owner" | "onRemove"> & { host: string; disabled: boolean }) {
  const t = useT()
  const last = owner?.rules.every((rule) => rule.host === host)
  return (
    <>
      <MenuSeparator />
      <MenuItem disabled={disabled} onClick={() => onRemove(host)}>
        <TrashIcon aria-hidden="true" />
        {owner && last ? t("net.menu.removeWithRoute", owner.name) : t("net.menu.remove")}
      </MenuItem>
    </>
  )
}

/** An HTTPRoute's certificate is set on its Gateway, which is the cluster's. */
function CertificateItem({
  owner,
  disabled,
  onPanel,
}: {
  owner?: Schemas.Route
  disabled: boolean
  onPanel: (panel: Panel) => void
}) {
  const t = useT()
  const gateway = owner?.origin.kind !== "Ingress"
  return (
    <MenuItem
      disabled={disabled || gateway}
      data-testid="domain-cert"
      onClick={() => onPanel("certificate")}
    >
      <CertificateIcon aria-hidden="true" />
      <span className="flex min-w-0 flex-col gap-0.5">
        {t("net.menu.certificate")}
        {gateway ? <span className="type-meta">{t("domainCert.gateway")}</span> : null}
      </span>
    </MenuItem>
  )
}

function waitingWords(
  t: Translate,
  waiting: RowProps["waiting"],
  name: string,
): string | undefined {
  if (waiting === "cause") return t("trace.waiting", name)
  if (waiting === "stopped") return t("trace.stopped", name)
  return waiting === "noReplica" ? t("trace.noReplica") : undefined
}

/** A domain the draft adds. */
export function AddedDomain({ change }: { change: Extract<Schemas.Change, { op: "addDomain" }> }) {
  return (
    <PendingRow changes={[change]}>
      <PendingHost host={change.hostname} state="added" />
    </PendingRow>
  )
}

function PendingRow({ changes, children }: { changes: Schemas.Change[]; children: ReactNode }) {
  const t = useT()
  const draft = useDraft()
  return (
    <li className="flex min-w-0 min-h-14 items-center justify-between gap-3 px-4 py-2.5">
      {children}
      <Button variant="ghost" size="sm" onClick={() => draft?.unstage(changes)}>
        <ArrowCounterClockwiseIcon aria-hidden="true" data-icon="inline-start" />
        {t("vars.undo")}
      </Button>
    </li>
  )
}

/** A host the draft changes: renamed, removed, or with changed settings. */
function PendingEdit({ edit, host }: { edit: Schemas.Change; host: string }) {
  if (edit.op === "renameDomain")
    return <PendingHost host={edit.to} was={edit.from} state="changed" />
  if (edit.op === "removeDomain") return <PendingHost host={edit.hostname} state="removed" />
  return <PendingHost host={host} state="changed" />
}

function PendingHost({
  host,
  was,
  state,
}: {
  host: string
  was?: string
  state: "added" | "changed" | "removed"
}) {
  const t = useT()
  return (
    <span className="flex min-w-0 items-center gap-1.5 text-sm">
      <GlobeIcon className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
      <span
        className={cn("truncate font-medium", state === "removed" && "text-tertiary line-through")}
        title={was ? `${was} → ${host}` : host}
        translate="no"
      >
        {host}
      </span>
      <span
        className={cn(
          "shrink-0 type-meta",
          state === "added"
            ? "text-ok-strong"
            : state === "changed"
              ? "text-warn-strong"
              : "text-fail-strong",
        )}
      >
        {state === "added"
          ? t("vars.state.added")
          : state === "changed"
            ? t("vars.state.changed")
            : t("vars.state.removed")}
      </span>
    </span>
  )
}
