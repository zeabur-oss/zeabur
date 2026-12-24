import { lazy, Suspense, useId, useState, type ReactNode } from "react"
import ArrowBendUpRightIcon from "~icons/ph/arrow-bend-up-right"
import ArrowCounterClockwiseIcon from "~icons/ph/arrow-counter-clockwise"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import CaretDownIcon from "~icons/ph/caret-down"
import CertificateIcon from "~icons/ph/certificate"
import DotsThreeIcon from "~icons/ph/dots-three"
import GlobeIcon from "~icons/ph/globe"
import HardHatIcon from "~icons/ph/hard-hat"
import ListMagnifyingGlassIcon from "~icons/ph/list-magnifying-glass"
import LockKeyIcon from "~icons/ph/lock-key"
import PencilSimpleIcon from "~icons/ph/pencil-simple"
import TrashIcon from "~icons/ph/trash"

import type { Schemas } from "@/api/client"
import { CopyButton } from "@/components/bits"
import { CertificateNote, DnsBlock, DomainTrouble } from "@/components/domain-setup"
import { useGateReason, type Gate } from "@/components/gate"
import { useDraft } from "@/components/plan/draft"
import type { PlanAsk } from "@/components/plan/planner"
import { AddressState } from "@/components/route-trace"
import { useSentence, useT, type Translate } from "@/i18n"
import { createdKey, entrance } from "@/lib/created"
import { cn } from "@/lib/utils"
import { isGateway, needsDns, servedByTraefik, withAccess, type DomainEntry } from "@/model/domains"
import { stagedSettings, type stagedDomains } from "@/model/draft"
import type { Overview } from "@/model/overview"
import {
  endpointsOf,
  hostUrl,
  routesOf,
  type Endpoint,
  type Network,
  type PublicRoute,
  type Service,
} from "@/model/service"
import { HostForm } from "@/routes/service/domain-form"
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
  loading: boolean
  checkedAt: number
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
  if (renaming && host)
    return (
      <li className="px-5 py-4">
        <HostForm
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
      </li>
    )
  return (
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
  )
}

type SettledProps = RowProps & {
  owner?: Schemas.Route
  onRename: () => void
  onRemove: (host: string) => void
}

function SettledRow(props: SettledProps) {
  const { entry, service, network, owner, suffixes, route } = props
  const { checkedAt, checking, onCheck, dnsOpen } = props
  const id = useId()
  const { host } = entry
  const check = route?.domain ?? undefined
  return (
    <li
      className={cn(
        "flex min-w-0 flex-col gap-3 px-5 py-3.5",
        host && entrance(createdKey.domain(host)),
      )}
      data-host={host}
    >
      <div className="flex min-w-0 items-center gap-x-3 gap-y-1 max-sm:flex-wrap max-sm:items-start">
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <HostLink entry={entry} />
          <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-0.5 text-sm">
            <State {...props} />
            <Marks entry={entry} owner={owner} check={check} />
            <Targets entry={entry} endpoints={endpointsOf(network, service)} />
          </div>
          <FailedHop route={props.waiting ? undefined : route} />
        </div>
        {/* On a phone the step is under the text, at its left edge. */}
        <div className="max-sm:order-last max-sm:-ml-3 max-sm:basis-full">
          <NextStep {...props} check={check} controls={id} />
        </div>
        <RowMenu {...props} check={check} />
      </div>
      {check ? <DomainTrouble check={check} /> : null}
      {check && host && dnsOpen ? (
        <DnsBlock
          id={id}
          host={host}
          check={check}
          suffixes={suffixes}
          checkedAt={checkedAt}
          checking={checking}
          onCheck={() => onCheck(host)}
        />
      ) : null}
    </li>
  )
}

function State({ route, waiting, loading, service }: SettledProps) {
  const t = useT()
  if (route)
    return <AddressState route={route} waiting={waitingWords(t, waiting, service.name)} bare />
  return loading ? <span className="text-secondary">{t("domain.checking")}</span> : null
}

function HostLink({ entry }: { entry: DomainEntry }) {
  const t = useT()
  const { host, https } = entry
  if (!host) return <span className="text-sm font-medium text-main">{t("net.anyHost")}</span>
  return (
    <span className="flex min-w-0 items-center gap-1">
      {host.includes("*") ? (
        <span className="min-w-0 text-sm font-medium wrap-anywhere text-main" translate="no">
          {host}
        </span>
      ) : (
        <a
          href={hostUrl({ host, https })}
          target="_blank"
          rel="noreferrer noopener"
          className="min-w-0 text-sm font-medium wrap-anywhere text-main hover:underline"
          translate="no"
        >
          {host}
          <ArrowSquareOutIcon
            className="ml-1 inline size-3 align-baseline text-tertiary max-sm:hidden"
            aria-hidden="true"
          />
          <span className="sr-only"> {t("common.newTab")}</span>
        </a>
      )}
      <CopyButton value={host} of={host} className="max-sm:hidden" />
    </span>
  )
}

/** What is set for the domain, beside its state. */
function Marks({
  entry: { host, https },
  owner,
  check,
}: {
  entry: DomainEntry
  owner?: Schemas.Route
  check?: Check
}) {
  const t = useT()
  return (
    <>
      {check?.setup === "valid" ? <CertificateNote certificate={check.certificate} /> : null}
      {host && https === false ? (
        <span className="text-warn-strong">{t("net.noHttps")}</span>
      ) : https === undefined ? (
        <span className="text-tertiary">{t("domains.gatewayHttps")}</span>
      ) : null}
      {owner ? <RouteMarks route={owner} host={host} /> : null}
    </>
  )
}

/** Maintenance first: the domain does not reach the service. */
function RouteMarks({ route, host }: { route: Schemas.Route; host?: string }) {
  const t = useT()
  const set = [
    { on: route.redirects?.some((r) => r.host === host), word: t("domainAccess.redirects") },
    { on: route.basicAuth, word: t("domainAccess.protected") },
    { on: route.ipAllow, word: t("domainAccess.allowed") },
    { on: route.errorPages, word: t("domainPages.withErrorPages") },
  ]
  return (
    <>
      {host && route.maintenance?.includes(host) ? (
        <span className="text-warn-strong" data-testid="in-maintenance">
          {t("domainPages.inMaintenance")}
        </span>
      ) : null}
      {set.map(({ on, word }) =>
        on ? (
          <span key={word} className="text-tertiary">
            {word}
          </span>
        ) : null,
      )}
    </>
  )
}

/** Why the domain is not reachable: the first check on the way that failed. */
function FailedHop({ route }: { route?: Schemas.RouteTraceView }) {
  const write = useSentence()
  const hop = route?.hops.find((h) => h.status === "failed" && h.step !== "certificate")
  return hop ? <p className="type-body text-secondary">{write(hop.message)}</p> : null
}

/** Where the domain sends requests: the port alone, or each path with its port. */
function Targets({ entry, endpoints }: { entry: DomainEntry; endpoints: Endpoint[] }) {
  const t = useT()
  const [only, ...more] = entry.paths
  const whole = only && more.length === 0 && (only.path ?? "/") === "/" && isPrefix(only)
  if (whole) return <span className="text-tertiary">{portWords(t, endpoints, only)}</span>
  return (
    <ul className="flex w-full flex-wrap gap-x-4 gap-y-0.5 type-body text-tertiary">
      {entry.paths.map((route, i) => (
        <li key={`${route.path ?? ""}/${route.backend}/${i}`}>
          <PathName route={route} /> → {portWords(t, endpoints, route)}
        </li>
      ))}
    </ul>
  )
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

/** One next step: the DNS record while the domain does not point here, else another check. */
function NextStep(props: SettledProps & { check?: Check; controls: string }) {
  const { check, route, checking, onCheck, dnsOpen } = props
  const { host } = props.entry
  const t = useT()
  if (!host || !route) return null
  if (check && (needsDns(check) || dnsOpen)) return <DnsToggle {...props} check={check} />
  return (
    <Button
      variant="ghost"
      size="sm"
      className="shrink-0"
      disabled={checking}
      onClick={() => onCheck(host)}
    >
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
      className="shrink-0"
      aria-expanded={dnsOpen}
      aria-controls={dnsOpen ? controls : undefined}
      onClick={() => onDns(!dnsOpen)}
    >
      {needsDns(check) ? t("domain.setUp") : t("domain.record")}
      <span className="sr-only"> {entry.host}</span>
      <CaretDownIcon
        aria-hidden="true"
        data-icon="inline-end"
        className={cn(dnsOpen && "rotate-180")}
      />
    </Button>
  )
}

type Panel = "certificate" | "redirect" | "pages" | "access"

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
              variant="muted"
              size="icon-sm"
              className="shrink-0"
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
  entry: { host },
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
  if (panel === "certificate") return <DomainCertificate {...drawer} host={host} />
  if (panel === "redirect") return <DomainAccess {...drawer} host={host} />
  return <DomainPages {...drawer} host={host} traefik={onTraefik(route)} />
}

/** Whether Traefik serves the route as an Ingress, whose password and allow list it can set. */
const onTraefik = (owner?: Schemas.Route) =>
  owner !== undefined && !isGateway(owner) && servedByTraefik(owner)

type ItemsProps = SettledProps & { check?: Check; onPanel: (panel: Panel) => void }

function MenuItems(props: ItemsProps) {
  const { entry, owner, service, gate, check, onDns, onPanel } = props
  const t = useT()
  const tool = service.provenance.tool
  const closed = useGateReason()(gate)
  const reason = tool ? t("ops.managedEdit", tool) : closed
  const disabled = reason !== undefined
  return (
    <>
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
      {check?.dns === "pointsHere" && !check.shared ? (
        <MenuItem onClick={() => onDns(true)}>
          <ListMagnifyingGlassIcon aria-hidden="true" />
          {t("domain.record")}
        </MenuItem>
      ) : null}
      {entry.host ? <RemoveItem {...props} host={entry.host} disabled={disabled} /> : null}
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
    <li className="flex min-w-0 items-center justify-between gap-3 px-5 py-3.5">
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
