import CaretRightIcon from "~icons/ph/caret-right"
import CheckCircleFillIcon from "~icons/ph/check-circle-fill"
import MinusCircleIcon from "~icons/ph/minus-circle"
import XCircleFillIcon from "~icons/ph/x-circle-fill"

import type { Schemas } from "@/api/client"
import { More } from "@/components/bits"
import { BrowserCheckLine, useBrowserCheck } from "@/components/browser-check"
import { DomainState } from "@/components/domain-setup"
import { StatusDot } from "@/components/status"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { useSentence, useT, type Translate } from "@/i18n"
import { cn } from "@/lib/utils"
import { checkUrl } from "@/model/browser-check"
import { severity } from "@/model/severity"

type Route = Schemas.RouteTraceView
type HopStatus = Schemas.HopStatus

const statusIcon = {
  ok: CheckCircleFillIcon,
  failed: XCircleFillIcon,
  unknown: MinusCircleIcon,
} as const

const statusTone: Record<HopStatus, string> = {
  ok: "text-ok",
  failed: "text-fail",
  unknown: "text-tertiary",
}

const verdict = {
  ok: { health: "ok", key: "trace.reachable", tone: "text-secondary" },
  failed: { health: severity.unreachable, key: "trace.unreachable", tone: "text-fail-strong" },
  unknown: { health: "idle", key: "trace.unverified", tone: "text-secondary" },
} as const

type Said = { health: Parameters<typeof StatusDot>[0]["health"]; text: string; tone: string }

const secureOf = (route: Route) =>
  route.hops.some((h) => h.step === "certificate" && h.status === "ok")

export const routeUrl = (route: Route) => `${secureOf(route) ? "https" : "http"}://${route.address}`

/** A domain as a link to it, and whether its certificate was checked. A wildcard opens nothing. */
export function Domain({ route }: { route: Route }) {
  const t = useT()
  const name = route.address.includes("*") ? (
    <span className="min-w-0 wrap-anywhere" translate="no">
      {route.address}
    </span>
  ) : (
    <a
      href={routeUrl(route)}
      target="_blank"
      rel="noreferrer noopener"
      className="min-w-0 wrap-anywhere hover:underline"
      translate="no"
    >
      {route.address}
      <span className="sr-only"> {t("common.newTab")}</span>
    </a>
  )
  return (
    <span className="flex min-w-0 flex-wrap items-center gap-x-2">
      {name}
      {secureOf(route) ? (
        <Badge variant="ok" translate="no">
          HTTPS
        </Badge>
      ) : null}
    </span>
  )
}

/** How one address stands, in one line; each check behind a disclosure when the cluster could
 * not tell. */
export function RouteState({
  route,
  waiting,
  troubled,
  onSetup,
}: {
  route: Route
  /** "Needs attention" says what is wrong with it, with its checks and the way to Networking. */
  troubled: boolean
  /** Said in place of the verdict when the address only waits on a cause shown elsewhere. */
  waiting?: string
  /** Opens Networking, where a domain not set up shows what to change. */
  onSetup?: () => void
}) {
  const t = useT()
  const lead = conclusion(route, waiting)
  const said: Said = waiting
    ? { health: "idle", text: waiting, tone: "text-secondary" }
    : { ...verdict[route.status], text: t(verdict[route.status].key) }
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <LeadLine route={route} lead={lead} said={said} onSetup={troubled ? undefined : onSetup} />
      {route.status === "unknown" && !troubled && !waiting && lead.kind !== "setup" ? (
        <RouteChecks route={route} />
      ) : null}
    </div>
  )
}

/** Each check on the way from the address to a ready replica, folded. */
export function RouteChecks({ route }: { route: Route }) {
  const t = useT()
  return (
    <Collapsible>
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {t("trace.showChecks")}
        <span className="sr-only"> {route.address}</span>
      </CollapsibleTrigger>
      <CollapsibleContent>
        <Hops route={route} />
      </CollapsibleContent>
    </Collapsible>
  )
}

function LeadLine({
  route,
  lead,
  said,
  onSetup,
}: {
  route: Route
  lead: Lead
  said: Said
  onSetup?: () => void
}) {
  const t = useT()
  if (lead.kind === "browser") return <BrowserCheckLine address={route.address} tls={lead.tls} />
  if (lead.kind === "verdict") return <Verdict said={said} />
  return (
    <span className="flex flex-wrap items-center gap-x-2">
      <DomainState check={lead.check} size="text-sm" />
      {onSetup ? (
        <More onClick={onSetup}>
          {t("verdict.reach.seeDetails")}
          <span className="sr-only"> {route.address}</span>
        </More>
      ) : null}
    </span>
  )
}

/** The state of an address for a row of its own: a dot and a few words. `ref` goes on the row, whose
 * domain the browser checks once it is on screen. */
export function useAddressState(route: Route, waiting: string | undefined) {
  const t = useT()
  const lead = conclusion(route, waiting)
  const browser = useBrowserCheck(
    route.address,
    lead.kind === "browser" && lead.tls,
    lead.kind === "browser",
  )
  const said = (): { health: Said["health"]; text: string } => {
    if (lead.kind === "browser")
      return { health: browser.health, text: t(`browserCheck.${browser.state}`) }
    if (lead.kind === "setup") return setupState(t, lead.check)
    if (waiting) return { health: "idle", text: waiting }
    return { health: verdict[route.status].health, text: t(verdict[route.status].key) }
  }
  return { ref: browser.ref, ...said() }
}

const setupHealth = {
  valid: "ok",
  invalid: severity.unreachable,
  pending: severity.issuingCertificate,
  elsewhere: severity.dnsElsewhere,
  unknown: "idle",
} as const

const setupState = (t: Translate, { setup, dns }: NonNullable<Route["domain"]>) =>
  setup === "invalid" && dns === "missing"
    ? { health: severity.dnsMissing, text: t("domain.noRecord") }
    : { health: setupHealth[setup], text: t(`domain.${setup}`) }

type Lead =
  | { kind: "setup"; check: NonNullable<Route["domain"]> }
  | { kind: "browser"; tls: boolean }
  | { kind: "verdict" }

/** The domain's setup when it is what to say. A check that failed needs someone; a certificate
 * being issued does not. */
function openSetup({ domain, status }: Route) {
  if (!domain || domain.setup === "valid") return undefined
  return domain.setup === "pending" && status === "failed" ? undefined : domain
}

/** One conclusion: the record or certificate to fix first, else the browser's check where the
 * cluster could not tell, else the cluster's verdict. The rest waits in the checks. */
function conclusion(route: Route, waiting: string | undefined): Lead {
  if (waiting) return { kind: "verdict" }
  const check = openSetup(route)
  if (check) return { kind: "setup", check }
  const tls = route.hops.some((h) => h.step === "certificate")
  const unverified = route.kind === "domain" && route.status === "unknown"
  if (unverified && checkUrl(route.address, tls) !== undefined) return { kind: "browser", tls }
  return { kind: "verdict" }
}

function Verdict({ said }: { said: Said }) {
  return (
    <span className={cn("flex items-center gap-1.5 text-sm", said.tone)}>
      <StatusDot health={said.health} />
      {said.text}
    </span>
  )
}

/** Each hop from the address to a ready replica as Zeabur checked it. */
function Hops({ route }: { route: Route }) {
  const t = useT()
  const write = useSentence()
  return (
    <ol className="flex flex-col gap-2.5 pt-2 pl-1" aria-label={t("trace.title")}>
      {route.hops.map((hop, i) => {
        const Icon = statusIcon[hop.status]
        return (
          <li key={`${hop.step}-${i}`} className="flex gap-2">
            <Icon
              className={cn("mt-0.5 size-4 shrink-0", statusTone[hop.status])}
              aria-hidden="true"
            />
            <div className="flex min-w-0 flex-col gap-0.5 text-sm">
              <span className="flex flex-wrap items-baseline gap-x-2">
                <span className="font-medium">{t(`trace.step.${hop.step}`)}</span>
                <span
                  className={cn(
                    "type-meta",
                    hop.status === "failed" ? "text-fail-strong" : "text-tertiary",
                  )}
                >
                  {t(`trace.hop.${hop.status}`)}
                </span>
              </span>
              <span className="text-secondary">{write(hop.message)}</span>
              {hop.expected || hop.saw ? (
                <span className="flex flex-wrap gap-x-3 type-meta text-tertiary">
                  {hop.expected ? (
                    <span>
                      {t("trace.expected")}
                      {t("common.colon")}
                      <span className="font-mono" translate="no">
                        {hop.expected}
                      </span>
                    </span>
                  ) : null}
                  {hop.saw ? (
                    <span>
                      {t("trace.saw")}
                      {t("common.colon")}
                      <span className="font-mono" translate="no">
                        {hop.saw}
                      </span>
                    </span>
                  ) : null}
                </span>
              ) : null}
            </div>
          </li>
        )
      })}
    </ol>
  )
}
