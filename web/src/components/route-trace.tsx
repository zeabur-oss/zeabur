import CaretRightIcon from "~icons/ph/caret-right"
import CheckCircleFillIcon from "~icons/ph/check-circle-fill"
import MinusCircleIcon from "~icons/ph/minus-circle"
import XCircleFillIcon from "~icons/ph/x-circle-fill"

import type { Schemas } from "@/api/client"
import { useBrowserCheck } from "@/components/browser-check"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { useSentence, useT, type Translate } from "@/i18n"
import { cn } from "@/lib/utils"
import { checkUrl } from "@/model/browser-check"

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

const stateWords = {
  noReplica: "trace.noReplica",
  noRecord: "domain.noRecord",
  certificateFailed: "domain.cert.failed",
  elsewhere: "domain.elsewhere",
  issuing: "domain.pending",
  reachable: "trace.reachable",
  unreachable: "trace.unreachable",
  unknown: "trace.unverified",
} as const

/** How an address of the service `name` stands, in words. */
export function addressWords(t: Translate, state: Schemas.AddressState, name: string): string {
  if (state === "waitsForService") return t("trace.waiting", name)
  return state === "stopped" ? t("trace.stopped", name) : t(stateWords[state])
}

/** Whether its certificate is one of the checks, so that people reach it over HTTPS. */
export const hasTls = (route: Route) => route.hops.some((h) => h.step === "certificate")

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

/** How a domain stands, as a dot and its words. Where the cluster can't tell, the browser checks it
 * once `ref`, which goes on its row, is on screen. That the browser reaches a domain (`works`) is
 * said beside the server's answer. */
export function useAddressState(route: Route | undefined, name: string, works: boolean) {
  const t = useT()
  const tls = route !== undefined && hasTls(route)
  const asks = route?.state === "unknown" && checkUrl(route.address, tls) !== undefined
  const browser = useBrowserCheck(route?.address ?? "", tls, asks)
  if (!route) return { ref: browser.ref }
  if (asks)
    return {
      ref: browser.ref,
      said: { health: browser.health, text: t(`browserCheck.${browser.state}`) },
    }
  const words = [
    addressWords(t, route.state, name),
    works ? t("browserCheck.reachable") : undefined,
  ].filter((word) => word !== undefined)
  return { ref: browser.ref, said: { health: route.health, text: words.join(t("common.dot")) } }
}

/** Each hop from the address to a ready replica as Zeabur checked it. */
export function Hops({ route }: { route: Route }) {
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
