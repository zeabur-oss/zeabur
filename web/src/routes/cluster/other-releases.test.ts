import { describe, expect, test } from "bun:test"

import { createElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import type { Schemas } from "@/api/client"
import { OtherReleases } from "@/routes/cluster/other-releases"

const web: Schemas.HelmReleaseView = {
  namespace: "shop",
  name: "web",
  chart: "nginx",
  version: "18.2.0",
  status: "deployed",
  revision: 2,
  managedBy: "Helm",
}

const render = (releases: Schemas.HelmReleaseView[]) =>
  renderToStaticMarkup(createElement(OtherReleases, { releases }))

describe("Other Helm releases", () => {
  test("a release shows its chart, version, namespace and tool, with nothing to change it", () => {
    const markup = render([web])
    expect(markup).toContain("Other Helm releases")
    expect(markup).toContain("nginx 18.2.0")
    expect(markup).toContain("shop")
    expect(markup).toContain("Helm")
    expect(markup).not.toMatch(/<button|<a /)
  })

  test("a release without a known chart still shows", () => {
    const markup = render([{ ...web, chart: undefined, version: undefined, managedBy: "Flux" }])
    expect(markup).toContain("web")
    expect(markup).toContain("Flux")
  })

  test("no releases show no section", () => {
    expect(render([])).toBe("")
  })
})
