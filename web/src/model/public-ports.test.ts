import { describe, expect, test } from "bun:test"

import { externalOf, openPortChange, portChoices } from "@/model/public-ports"
import type { Endpoint } from "@/model/service"

const workload = { kind: "Deployment", name: "web" } as const
const choice = {
  value: "web/8080/TCP",
  label: "web:8080 TCP",
  from: "web",
  port: 8080,
  protocol: "TCP",
} as const

describe("the external port of a public port", () => {
  test.each([
    ["", undefined],
    [" 12345 ", 12345],
    ["0", Number.NaN],
    ["65536", Number.NaN],
    ["80a", Number.NaN],
    ["1.5", Number.NaN],
  ])("%p reads as %p", (text, port) => {
    expect(externalOf(text)).toBe(port)
  })

  test("another port goes in the change, the same port or none leaves it out", () => {
    expect(openPortChange(workload, choice, 12345)).toEqual({
      op: "publicPort",
      workload,
      service: "web",
      port: 8080,
      protocol: "TCP",
      external: 12345,
    })
    for (const external of [undefined, 8080]) {
      expect(openPortChange(workload, choice, external)).not.toHaveProperty("external")
    }
  })
})

test("a port that a public port opens is not offered again, whatever its external port", () => {
  const port = (n: number) =>
    ({ port: n, protocol: "TCP", transport: "TCP" }) as Endpoint["ports"][number]
  const web = { name: "web", ports: [port(8080), port(9090)] } as Endpoint
  const opened = {
    name: "web-public-8080",
    type: "LoadBalancer",
    ports: [port(12345)],
    opens: { service: "web", port: 8080, protocol: "TCP" },
  } as Endpoint
  expect(portChoices([web], [opened]).map((c) => c.port)).toEqual([9090])
})

describe("a port number on TCP and UDP", () => {
  const dns = {
    name: "dns",
    ports: [
      { port: 53, protocol: "TCP", transport: "TCP" },
      { port: 53, protocol: "UDP", transport: "UDP" },
    ],
  } as Endpoint
  const udpOpen = {
    name: "dns-public-53-udp",
    type: "LoadBalancer",
    ports: [{ port: 53, protocol: "UDP", transport: "UDP" }],
    opens: { service: "dns", port: 53, protocol: "UDP" },
  } as Endpoint

  test("is two choices, and the change opens the chosen one", () => {
    const choices = portChoices([dns], [])
    expect(new Set(choices.map((c) => c.value)).size).toBe(2)
    const udp = choices.find((c) => c.label === "dns:53 UDP")
    expect(udp && openPortChange(workload, udp, undefined)).toMatchObject({
      service: "dns",
      port: 53,
      protocol: "UDP",
    })
  })

  test("stays a choice on TCP while only UDP is open", () => {
    expect(portChoices([dns], [udpOpen]).map((c) => c.protocol)).toEqual(["TCP"])
  })

  test("names UDP when a UDP port speaks HTTPS", () => {
    const web = {
      name: "web",
      ports: [{ port: 443, protocol: "HTTPS", transport: "UDP" }],
    } as Endpoint
    expect(portChoices([web], [])[0]?.label).toBe("web:443 UDP")
  })
})
