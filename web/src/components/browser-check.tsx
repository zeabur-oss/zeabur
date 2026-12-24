import { useEffect } from "react"

import type { Schemas } from "@/api/client"
import { StatusDot } from "@/components/status"
import { Button } from "@zeabur-oss/design-system/components/button"
import { useT } from "@/i18n"
import { useSeen } from "@/lib/in-view"
import { store } from "@/lib/stores"
import { domainIn, verdictOf } from "@/model/address-reach"
import { severity } from "@/model/severity"
import { CHECK_EVERY, check, checkUrl, due, type BrowserCheck } from "@/model/browser-check"

type Diagnosis = Schemas.Diagnosis

const checks = store<ReadonlyMap<string, BrowserCheck>>(new Map())

const put = (url: string, result: BrowserCheck) =>
  checks.set(new Map(checks.get()).set(url, result))

function start(url: string) {
  const before = checks.get().get(url)?.state
  if (before === "checking") return
  put(url, { state: "checking", last: before === "skipped" ? undefined : before })
  void check(url, (u, init) => fetch(u, init), Date.now).then((result) => put(url, result))
}

/** Checks a domain from the person's browser now, where the browser can check it. */
export function checkFromBrowser(address: string, tls: boolean) {
  const url = checkUrl(address, tls)
  if (url) start(url)
}

/** The last result for a domain, as the lines on screen checked it. */
export function useBrowserChecks(): (address: string, tls: boolean) => BrowserCheck | undefined {
  const results = checks.useValue()
  return (address, tls) => {
    const url = checkUrl(address, tls)
    return url ? results.get(url) : undefined
  }
}

const httpsUrl = (address?: string) => (address ? checkUrl(address, true) : undefined)

/** Whether each of `diagnoses` is a problem: a domain without a DNS record that points here is
 * checked from the browser over https, which a CDN serves also where the cluster does not. It is
 * checked again when the diagnoses were read again (`readAt`), at most once a minute. */
export function useVerdicts(diagnoses: Diagnosis[], readAt: number) {
  const results = checks.useValue()
  const urls = diagnoses.flatMap((d) => httpsUrl(domainIn(d)) ?? []).join(" ")
  useEffect(() => {
    for (const url of urls.split(" ").filter(Boolean))
      if (due(checks.get().get(url), Date.now())) start(url)
  }, [urls, readAt])
  return (d: Diagnosis) => verdictOf(d, (address) => results.get(httpsUrl(address) ?? ""))
}

/** Whether the person's browser reaches a domain the cluster could not check: once `ref` is on
 * screen and the tab is visible, again at most once a minute or when asked. */
export function useBrowserCheck(address: string, tls: boolean, on = true) {
  const [ref, seen] = useSeen<HTMLElement>()
  const url = on ? checkUrl(address, tls) : undefined
  const result = checks.useValue().get(url ?? "") ?? (url ? undefined : { state: "skipped" })

  useEffect(() => {
    if (!url || !seen) return undefined
    const run = () => {
      if (document.visibilityState === "visible" && due(checks.get().get(url), Date.now()))
        start(url)
    }
    run()
    const timer = setInterval(run, CHECK_EVERY)
    document.addEventListener("visibilitychange", run)
    return () => {
      clearInterval(timer)
      document.removeEventListener("visibilitychange", run)
    }
  }, [url, seen])

  const state = result?.state ?? "checking"
  return { ref, state, health: browserHealth[state], again: url ? () => start(url) : undefined }
}

const browserHealth = {
  reachable: "ok",
  unreachable: severity.dnsElsewhere,
  checking: "idle",
  skipped: "idle",
} as const

/** The browser's result in one line, with a way to check again. What to do about a domain it does
 * not reach is under "Needs attention". */
export function BrowserCheckLine({ address, tls }: { address: string; tls: boolean }) {
  const t = useT()
  const { ref, state, health, again } = useBrowserCheck(address, tls)
  return (
    <div ref={ref} className="flex flex-col gap-0.5 text-sm">
      <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
        <span className="flex items-center gap-1.5 text-secondary" role="status">
          <StatusDot health={health} />
          {t(`browserCheck.${state}`)}
        </span>
        {again ? (
          <Button variant="link" size="xs" disabled={state === "checking"} onClick={again}>
            {t("browserCheck.again")}
          </Button>
        ) : null}
      </span>
      {state === "reachable" ? (
        <span className="type-meta text-tertiary">{t("browserCheck.scope")}</span>
      ) : null}
    </div>
  )
}
