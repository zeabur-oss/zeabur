import { useEffect } from "react"

import { useSeen } from "@/lib/in-view"
import { store } from "@/lib/stores"
import { severity } from "@/model/severity"
import { CHECK_EVERY, check, checkUrl, due, type BrowserCheck } from "@/model/browser-check"

const checks = store<ReadonlyMap<string, BrowserCheck>>(new Map())

const put = (url: string, result: BrowserCheck) =>
  checks.set(new Map(checks.get()).set(url, result))

function start(url: string) {
  if (checks.get().get(url)?.state === "checking") return
  put(url, { state: "checking" })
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
  return { ref, state, health: browserHealth[state] }
}

const browserHealth = {
  reachable: "ok",
  unreachable: severity.dnsElsewhere,
  checking: "idle",
  skipped: "idle",
} as const
