import { expect, test } from "bun:test"
import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import { createElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import { accountQuery, clusterAdminQuery } from "@/api/members"
import { projectNamesQuery, projectsQuery } from "@/api/queries/projects"
import { sessionQuery } from "@/api/queries/session"
import { useClusterAdmin } from "@/components/gate"
import { useProjectTitle } from "@/components/members/access"
import { useOwnTerminal } from "@/components/open-terminal"

function render(client: QueryClient, read: () => string) {
  return renderToStaticMarkup(createElement(QueryClientProvider, { client }, createElement(read)))
}

test("the dock knows where to open without asking for account roles", () => {
  const client = new QueryClient()
  client.setQueryData(sessionQuery.queryKey, { signsIn: false, ownTerminal: "app" })
  expect(render(client, () => useOwnTerminal() ?? "dock")).toBe("app")
  expect(client.getQueryState(clusterAdminQuery.queryKey)).toBeUndefined()
  client.setQueryData(clusterAdminQuery.queryKey, { allowed: true })
  expect(render(client, () => (useClusterAdmin() ? "admin" : "member"))).toBe("admin")
  expect(client.getQueryState(accountQuery.queryKey)).toBeUndefined()
})

test("Members uses the namespace until it knows the title", () => {
  const client = new QueryClient()
  const title = () => useProjectTitle()("shop")
  expect(render(client, title)).toBe("shop")
  client.setQueryData(projectNamesQuery.queryKey, {
    items: [
      {
        name: "shop",
        displayName: "Store",
        id: "projects/shop",
        adopted: true,
        system: false,
        origin: { apiVersion: "v1", kind: "Namespace", name: "shop" },
      },
    ],
  })
  expect(render(client, title)).toBe("Store")
  expect(client.getQueryState(projectsQuery.queryKey)).toBeUndefined()
})
