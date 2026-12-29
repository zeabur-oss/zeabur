import { describe, expect, test } from "bun:test"

import {
  addressChanges,
  addressRow,
  appChange,
  formOf,
  hostOf,
  type ConnectedApp,
} from "@/model/connected-apps"

const grafana: ConnectedApp = {
  clientId: "grafana-8f3a1c2b",
  name: "Grafana",
  kind: "server",
  addresses: ["https://grafana.example.com:8443/login/generic_oauth"],
  clusterAccess: false,
  otherAudiences: [],
  usedByZeabur: false,
}

describe("hostOf", () => {
  test("an app is where its first address is", () => {
    expect(hostOf(grafana)).toBe("grafana.example.com:8443")
  })

  test("an app on a person's computer, or without an address, has no host", () => {
    expect(hostOf({ ...grafana, addresses: ["http://127.0.0.1:8000/"] })).toBeUndefined()
    expect(hostOf({ ...grafana, addresses: [] })).toBeUndefined()
  })
})

describe("appChange", () => {
  test("a new app says where it runs, and leaves out an empty home address", () => {
    const form = {
      ...formOf(undefined),
      name: "Notes",
      addresses: [addressRow("https://n.example/")],
    }
    expect(appChange(form, undefined)).toEqual({
      op: "connectApp",
      name: "Notes",
      kind: "server",
      addresses: ["https://n.example/"],
      homeUrl: undefined,
      clusterAccess: false,
    })
  })

  test("an unchanged form edits an app to what it already is", () => {
    const app = { ...grafana, homeUrl: "https://grafana.example.com/", clusterAccess: true }
    expect(appChange(formOf(app), app)).toEqual({
      op: "editApp",
      clientId: app.clientId,
      name: app.name,
      addresses: app.addresses,
      homeUrl: app.homeUrl,
      clusterAccess: true,
    })
  })
})

test("addressChanges tells new addresses from removed ones", () => {
  expect(addressChanges(["https://a/", "https://b/"], ["https://b/", "https://c/"])).toEqual({
    added: ["https://c/"],
    removed: ["https://a/"],
  })
})
