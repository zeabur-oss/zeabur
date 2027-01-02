// Stubs of API answers for specs, bound to the operations of the generated client
// (src/api/zeabur.ts). The operation fixes the request it matches and the type of the body, so a
// stub stops type-checking when the server's answer changes shape.
import type { Page, Route } from "@playwright/test"

import * as api from "../src/api/zeabur.ts"
import type { Problem } from "../src/api/zeabur.ts"
import { expect } from "./fixtures.ts"

type Api = typeof api

/** A function of the generated client that sends one request. */
export type Operation = {
  [K in keyof Api]: Api[K] extends (...args: never[]) => Promise<unknown> ? K : never
}[keyof Api]

type Args<K extends Operation> = Parameters<Api[K]>
type Answer<K extends Operation> = Awaited<ReturnType<Api[K]>>

/** The method and path the generated client sends for an operation, read by calling it with a
 * fetch that only records the request. */
async function requestOf<K extends Operation>(operation: K, args: Args<K>) {
  const real = globalThis.fetch
  let sent: { method: string; path: string } | undefined
  globalThis.fetch = (input: RequestInfo | URL, init?: RequestInit) => {
    sent = {
      method: init?.method ?? "GET",
      path: new URL(String(input), "http://stub").pathname,
    }
    return Promise.reject(new Error("recorded"))
  }
  try {
    await (api[operation] as (...args: unknown[]) => Promise<unknown>)(...args)
  } catch {
    // The recording fetch always refuses.
  } finally {
    globalThis.fetch = real
  }
  if (!sent) throw new Error(`${operation} sent no request`)
  return sent
}

/** Handles the operation's requests from now on; a later stub of the same request wins. Gives
 * the number of requests handled so far. */
async function on<K extends Operation>(
  page: Page,
  operation: K,
  args: Args<K>,
  handle: (route: Route) => Promise<void>,
) {
  const { method, path } = await requestOf(operation, args)
  let handled = 0
  await page.route(
    (url) => url.pathname === path,
    (route) => {
      if (route.request().method() !== method) return route.fallback()
      handled += 1
      return handle(route)
    },
  )
  return () => handled
}

/** Answers the operation with this body. */
export async function answer<K extends Operation>(
  page: Page,
  operation: K,
  args: Args<K>,
  body: Answer<K>,
) {
  return on(page, operation, args, (route) => route.fulfill({ json: body }))
}

/** Answers the operation with what `next` makes of each request. */
export async function answerWith<K extends Operation>(
  page: Page,
  operation: K,
  args: Args<K>,
  next: (request: ReturnType<Route["request"]>) => Answer<K>,
) {
  return on(page, operation, args, (route) => route.fulfill({ json: next(route.request()) }))
}

/** Refuses the operation with this problem, under its own status. */
export async function refuse<K extends Operation>(
  page: Page,
  operation: K,
  args: Args<K>,
  problem: Problem,
) {
  return on(page, operation, args, (route) =>
    route.fulfill({
      status: problem.status,
      contentType: "application/problem+json",
      body: JSON.stringify(problem),
    }),
  )
}

/** Answers the operation with the server's answer, changed. */
export async function change<K extends Operation>(
  page: Page,
  operation: K,
  args: Args<K>,
  edit: (body: Answer<K>) => Answer<K>,
) {
  return on(page, operation, args, async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: edit((await response.json()) as Answer<K>) })
  })
}

/** Keep a response pending while the test checks what the person sees. */
export function gate() {
  let release!: () => void
  const until = new Promise<void>((resolve) => (release = resolve))
  return { until, release }
}

/** Holds the operation's requests until `until` settles, then lets them through. */
export async function hold<K extends Operation>(
  page: Page,
  operation: K,
  args: Args<K>,
  until: Promise<void>,
) {
  return on(page, operation, args, async (route) => {
    await until
    // The page may have closed meanwhile.
    await route.continue().catch(() => undefined)
  })
}

/** Answers with the project as it is, but for the databases of one provider, which `why` keeps
 * from being read. */
export const unreadDatabases = (page: Page, project: string, why: api.Status) =>
  change(page, "getProject", [project], (body) => ({
    ...body,
    databases: {
      items: [],
      errors: why.code === 404 ? [] : [why],
      operators: body.databases.operators
        .filter((operator) => operator.engine === "postgresql")
        .map((operator) => ({ ...operator, error: why })),
    },
  }))

/** What the server says of a provider that did not answer in time. */
export const noAnswer: api.Status = {
  code: 504,
  reason: "Timeout",
  message: "the read took too long",
  details: { kind: "clusters", group: "postgresql.cnpg.io" },
}

/** Reads a project's part in full. A partial answer cannot show that an object is gone. */
async function whole<T extends { errors: unknown[] }>(page: Page, project: string, part = "") {
  const path = `/api/v1/projects/${encodeURIComponent(project)}${part}`
  const response = await page.request.get(path)
  expect(response.ok()).toBe(true)
  const body = (await response.json()) as T
  expect(body.errors).toEqual([])
  return body
}

export const projectDocument = (page: Page, project: string) =>
  whole<api.ProjectDocument>(page, project)

export const databases = async (page: Page, project: string) =>
  (await whole<api.ProjectDatabases>(page, project, "/databases")).items

/** The names of the project's PersistentVolumeClaims. */
export async function claims(page: Page, project: string) {
  const part = "/objects?kinds=core/persistentvolumeclaims"
  const { items } = await whole<api.ObjectList>(page, project, part)
  const kind = items.find((k) => !k.group && k.resource === "persistentvolumeclaims")
  if (!kind?.listed) throw new Error(`Claims of ${project} were not listed`)
  return kind.items.map((claim) => claim.name).sort()
}

/** Answers the project with these object stores. */
export const storesOf = (
  page: Page,
  project: string,
  objectStorage: Answer<"getProject">["objectStorage"],
) => change(page, "getProject", [project], (document) => ({ ...document, objectStorage }))

/** `plan`, which now asks before it is applied. */
export const asking = (plan: api.PlanResponse): api.PlanResponse => ({
  ...plan,
  decision: { ...plan.decision, answer: "ask", reasons: [{ reason: "warning" }] },
})
