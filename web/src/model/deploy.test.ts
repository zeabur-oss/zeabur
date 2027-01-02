import { expect, test } from "bun:test"

import type { AppTemplate } from "@/model/app-templates"
import { madeBy } from "@/model/deploy"

test("a template's service comes before the databases it uses and the services beside it", () => {
  const services: AppTemplate["services"] = [
    { name: "ghost-mysql", engine: "mysql" },
    { name: "ghost" },
    { name: "ghost-worker" },
  ]
  const app = { main: { kind: "Deployment", name: "ghost" }, services } as AppTemplate
  expect(madeBy(app)).toEqual({
    first: "ghost",
    stores: [{ name: "ghost-mysql", engine: "mysql" }],
    others: ["ghost-worker"],
  })
  expect(madeBy({ services: [{ name: "db", engine: "postgresql" }] } as AppTemplate)).toEqual({
    first: "db",
    stores: [],
    others: [],
  })
})
