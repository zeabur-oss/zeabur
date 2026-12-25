import { describe, expect, test } from "bun:test"

import { joinCommands, joinPorts, joinPrompt, validSshAddress } from "@/model/add-server"

const join = { existing: "root@203.0.113.10", next: "root@203.0.113.20", role: "worker" } as const

describe("joining a server", () => {
  test("the configuration with the token goes straight to the new server", () => {
    expect(joinCommands(join).send).toBe(
      "ssh root@203.0.113.10 sudo zeatend node add | ssh root@203.0.113.20 sudo zeatend node join",
    )
  })

  test("a server that also manages the cluster asks for that role, and for etcd's ports in both directions", () => {
    expect(joinCommands({ ...join, role: "server" }).send).toContain("node add --role server |")
    expect(joinPrompt({ ...join, role: "server" })).toContain("Role: server")
    expect(joinPorts("k3s", "server")).toMatchObject({
      toServers: "TCP 6443",
      managers: "TCP 2379, 2380",
    })
    expect(joinPorts("k3s", "worker").managers).toBeUndefined()
  })

  test.each(["root@203.0.113.10", "vps-1", "deploy@host.example.com", "root@2001:db8::1"])(
    "%s is an address",
    (address) => expect(validSshAddress(address)).toBe(true),
  )

  test.each(["-oProxyCommand=x", "root@-x", "a b", "vps-1;reboot", "$(id)", "root@a|b", "`id`"])(
    "%s never reaches a command",
    (address) => expect(validSshAddress(address)).toBe(false),
  )
})
