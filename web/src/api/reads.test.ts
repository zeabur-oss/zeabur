import { afterEach, beforeEach, describe, expect, test } from "bun:test"
import { QueryObserver } from "@tanstack/react-query"
import { createElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import { ApiError, isUnread, localProblem, unreadWhy, type Problem, shownData } from "@/api/client"
import { queryClient } from "@/api/queries"
import { refetchStale, useStaleSince } from "@/api/stale"

const Since = () => useStaleSince()
const staleSince = () => Number(renderToStaticMarkup(createElement(Since)))

const failure = (status: number, problem: Partial<Problem> = {}) =>
  new ApiError(status, { ...localProblem(status, "No answer."), ...problem })
const gone = failure(404, { type: "/problems/not-found" })
const refused = failure(403, { type: "/problems/forbidden" })

/** A read shown on a page: `answer` gives what it reads next, or the error. */
let answer: () => string
let read: ReturnType<typeof observed>
let leave = () => {}

const observed = () =>
  new QueryObserver(queryClient, {
    queryKey: ["read"],
    queryFn: () => answer(),
    retry: false,
  })

beforeEach(() => {
  read = observed()
})
afterEach(() => {
  leave()
  queryClient.clear()
})

const fails = (error: Error) => () => {
  throw error
}

async function shown(first: () => string, ...later: (() => string)[]) {
  leave()
  answer = first
  leave = read.subscribe(() => {})
  let result = await read.refetch()
  for (const next of later) {
    answer = next
    result = await read.refetch()
  }
  return result
}

describe("a read that fails", () => {
  test.each([
    ["with no answer", failure(0)],
    ["with an error", failure(500)],
    ["with a proxy's 403", failure(403)],
    ["with a proxy's 404", failure(404)],
  ])("%s is unread before the first success, and old after it", async (_, error) => {
    const before = await shown(fails(error))
    expect(isUnread(before)).toBe(true)
    expect(unreadWhy(before)).toBe(error)
    expect(staleSince()).toBe(0)

    const after = await shown(() => "web", fails(error))
    expect(isUnread(after)).toBe(false)
    expect(unreadWhy(after)).toBeNull()
    expect(shownData(after)).toBe("web")
    expect(staleSince()).toBe(after.dataUpdatedAt)
  })

  test.each([
    ["404 says that the object is gone", gone],
    ["403 says that the person may not see it", refused],
  ])("with the server's %s, also after the first success", async (_, denial) => {
    const after = await shown(() => "web", fails(denial))
    expect(isUnread(after)).toBe(true)
    expect(shownData(after)).toBeUndefined()
    expect(staleSince()).toBe(0)
  })
})

test("a failed read that no page shows any more is not old", async () => {
  await shown(() => "web", fails(failure(500)))
  leave()
  expect(staleSince()).toBe(0)
})

test("reading the old data again makes it current", async () => {
  await shown(() => "web", fails(failure(500)))
  answer = () => "api"
  await refetchStale()
  expect(read.getCurrentResult().data).toBe("api")
  expect(staleSince()).toBe(0)
})
