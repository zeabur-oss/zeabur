import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import CheckCircleFillIcon from "~icons/ph/check-circle-fill"
import MinusCircleIcon from "~icons/ph/minus-circle"
import XCircleFillIcon from "~icons/ph/x-circle-fill"

import type { Schemas } from "@/api/client"
import { useBrowserCheck } from "@/components/browser-check"
import { useDomainWords } from "@/components/domain-setup"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { useSentence, useT } from "@/i18n"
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
  ok: { health: "ok", key: "trace.reachable" },
  failed: { health: severity.unreachable, key: "trace.unreachable" },
  unknown: { health: "idle", key: "trace.unverified" },
} as const

/** Whether its certificate is one of the checks, so that people reach it over HTTPS. */
export const hasTls = (route: Route) => route.hops.some((h) => h.step === "certificate")

/** Each check on the way from the address to a ready replica, folded. */
export function RouteChecks({ route }: { route: Route }) {
  const t = useT()
  return (
    <Collapsible>
      <CollapsibleTrigger variant="disclosure">
        {t("trace.showChecks")}
        <span className="sr-only"> {route.address}</span>
      </CollapsibleTrigger>
      <CollapsibleContent>
        <Hops route={route} />
      </CollapsibleContent>
    </Collapsible>
  )
}

/** The state of an address as the cluster knows it, as a dot and its words; undefined where only a
 * browser can tell. */
export function useAddressWords() {
  const t = useT()
  const words = useDomainWords()
  return (route: Route, waiting: string | undefined) => {
    const lead = conclusion(route, waiting)
    if (lead.kind === "browser") return undefined
    if (lead.kind === "setup") return words(lead.check)
    if (waiting) return { health: "idle" as const, text: waiting }
    return { health: verdict[route.status].health, text: t(verdict[route.status].key) }
  }
}

/** The same for a row of its own. `ref` goes on the row, whose domain the browser checks once it is
 * on screen where the cluster can't tell. */
export function useAddressState(route: Route | undefined, waiting: string | undefined) {
  const t = useT()
  const words = useAddressWords()
  const lead = route && conclusion(route, waiting)
  const browser = useBrowserCheck(
    route?.address ?? "",
    lead?.kind === "browser" && lead.tls,
    lead?.kind === "browser",
  )
  const said =
    route &&
    (words(route, waiting) ?? { health: browser.health, text: t(`browserCheck.${browser.state}`) })
  return { ref: browser.ref, said }
}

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
  const tls = hasTls(route)
  const unverified = route.kind === "domain" && route.status === "unknown"
  if (unverified && checkUrl(route.address, tls) !== undefined) return { kind: "browser", tls }
  return { kind: "verdict" }
}

/** Each hop from the address to a ready replica as Zeabur checked it. */
export function Hops({ route }: { route: Route }) {
  const t = useT()
  const write = useSentence()
  return (
    <ol className="divide-y divide-rule" aria-label={t("trace.title")}>
      {route.hops.map((hop, i) => {
        const Icon = statusIcon[hop.status]
        return (
          <ListRow
            key={`${hop.step}-${i}`}
            leading={
              <Icon
                className={cn("mt-0.5 size-4 shrink-0", statusTone[hop.status])}
                aria-hidden="true"
              />
            }
            title={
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
            }
            description={
              <div className="flex min-w-0 flex-col gap-0.5">
                <span>{write(hop.message)}</span>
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
            }
          />
        )
      })}
    </ol>
  )
}
