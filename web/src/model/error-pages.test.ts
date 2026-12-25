import { describe, expect, test } from "bun:test"
import {
  defaultPage,
  ERROR_KEYS,
  pageChanges,
  pagesOf,
  pagesUndo,
  sharedText,
  textOf,
  withStaged,
  type Pages,
} from "@/model/error-pages"

const route = { kind: "Ingress", name: "web" } as const
const defaults: Pages = {
  maintenance: "m",
  badGateway: "502",
  serviceUnavailable: "503",
  gatewayTimeout: "504",
}
const off = { maintenance: false, errorPages: false }

describe("pagesOf", () => {
  test("needs all four pages", () => {
    expect(pagesOf({ "maintenance.html": "m" })).toBeUndefined()
    expect(
      pagesOf({ "maintenance.html": "m", "502.html": "a", "503.html": "b", "504.html": "c" }),
    ).toEqual({ maintenance: "m", badGateway: "a", serviceUnavailable: "b", gatewayTimeout: "c" })
  })
})

describe("pageChanges", () => {
  test("without a page server, maintenance deploys one with every page before the switch", () => {
    const changes = pageChanges(
      route,
      "www.example.com",
      { ...off, server: false, defaults },
      { maintenance: true, errorPages: false, edited: { badGateway: "mine" } },
    )
    expect(changes).toEqual([
      { op: "pageServer", ...defaults, badGateway: "mine" },
      { op: "maintenance", route, hostname: "www.example.com", enabled: true },
    ])
  })

  test("later edits send only the changed pages", () => {
    const changes = pageChanges(
      route,
      "www.example.com",
      { ...off, server: true, pages: defaults, defaults },
      { ...off, edited: { maintenance: "m", gatewayTimeout: "new" } },
    )
    expect(changes).toEqual([{ op: "errorPageHtml", gatewayTimeout: "new" }])
  })

  test("turning off writes no pages", () => {
    const changes = pageChanges(
      route,
      "www.example.com",
      { maintenance: false, errorPages: true, server: true, pages: defaults, defaults },
      { ...off, edited: {} },
    )
    expect(changes).toEqual([{ op: "errorPages", route, enabled: false }])
  })

  test("with a page server, maintenance only switches", () => {
    const changes = pageChanges(
      route,
      "www.example.com",
      { ...off, server: true, pages: defaults, defaults },
      { maintenance: true, errorPages: false, edited: {} },
    )
    expect(changes).toEqual([
      { op: "maintenance", route, hostname: "www.example.com", enabled: true },
    ])
  })
})

describe("textOf", () => {
  const text = { heading: `Tom & "Jerry's" <shop>`, line: "Back at 5 & 6" }
  const page = defaultPage("en", "Shop", text.heading, text.line)

  test("reads back the title and text of a page Zeabur wrote", () => {
    expect(textOf(page)).toEqual(text)
  })

  test("a page changed by hand has no title and text of its own", () => {
    expect(textOf(page.replace("</main>", "<img></main>"))).toBeUndefined()
  })

  test("several pages share a text only when it is the same in all", () => {
    expect(sharedText([page, defaultPage("en", "Shop", text.heading, text.line)])).toEqual(text)
    expect(sharedText([page, defaultPage("en", "Shop", "Other", text.line)])).toBeUndefined()
  })
})

describe("taking back a staged page setting", () => {
  const maintenance = {
    op: "maintenance",
    route,
    hostname: "www.example.com",
    enabled: true,
  } as const
  const errorPages = { op: "errorPages", route, enabled: true } as const

  test("keeps the text typed for the other setting", () => {
    const html = { op: "errorPageHtml", maintenance: "mine", badGateway: "ours" } as const
    expect(pagesUndo([html, maintenance], [maintenance], ["maintenance"])).toEqual({
      dropped: html,
      left: { op: "errorPageHtml", badGateway: "ours" },
    })
    expect(pagesUndo([html], [], ["gatewayTimeout"])).toEqual({})
  })

  test("a new page server stays while another setting needs it", () => {
    const server = { op: "pageServer", ...defaults } as const
    expect(pagesUndo([server, errorPages, maintenance], [errorPages], ERROR_KEYS)).toEqual({})
    expect(pagesUndo([server, errorPages], [errorPages], ERROR_KEYS)).toEqual({ dropped: server })
  })

  test("a second drawer starts from the pages the first one staged", () => {
    const server = { op: "pageServer", ...defaults, maintenance: "mine" } as const
    const changes = pageChanges(
      route,
      "www.example.com",
      { ...off, server: false, defaults: withStaged(defaults, [server]) },
      { maintenance: false, errorPages: true, edited: {} },
    )
    expect(changes).toContainEqual({ op: "pageServer", ...defaults, maintenance: "mine" })
  })
})
