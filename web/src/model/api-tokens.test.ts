import { describe, expect, it } from "bun:test"

import {
  expired,
  projectTokens,
  rightsLines,
  serverOf,
  sortTokens,
  validAddress,
  validName,
  withServer,
  type TokenPlace,
} from "@/model/api-tokens"

describe("names", () => {
  it("takes what kube-apiserver takes as a ServiceAccount's name", () => {
    expect(validName("github-actions")).toBe(true)
    expect(validName("CI")).toBe(false)
    expect(validName("-ci")).toBe(false)
    expect(validName("a".repeat(64))).toBe(false)
  })
})

describe("expiry", () => {
  it("is past once its time has come, and unknown is not past", () => {
    const now = Date.parse("2026-11-06T00:00:00Z")
    expect(expired("2026-11-05T23:59:59Z", now)).toBe(true)
    expect(expired("2026-11-06T00:00:01Z", now)).toBe(false)
    expect(expired(undefined, now)).toBe(false)
  })
})

describe("where a token differs from its roles", () => {
  it("is one line for projects with the same difference, and one for each with a binding to name", () => {
    const place = (
      namespace: string | undefined,
      more: TokenPlace["more"],
      outside: string[] = [],
      groups: string[] = [],
    ) => ({
      namespace,
      more,
      missing: [],
      outside: outside.map((name) => ({ kind: "RoleBinding", name })),
      groups: groups.map((name) => ({ kind: "RoleBinding", name })),
    })
    const lines = rightsLines([
      place(undefined, ["readLogs"], ["everywhere"]),
      place("blog", ["see"]),
      place("payments", ["see"], ["by-hand"]),
      place("shop", ["see"]),
      place("team", ["see"], [], ["everyone"]),
    ])
    expect(lines.map(({ names }) => names)).toEqual([[], ["blog", "shop"], ["payments"], ["team"]])
  })
})

describe("a project's tokens", () => {
  it("are those with a role in it, with that role", () => {
    const tokens = [
      { name: "ci", projects: [{ project: "blog", role: "developer" as const }] },
      {
        name: "grafana",
        projects: [
          { project: "blog", role: "developer" as const },
          { project: "shop", role: "viewer" as const },
        ],
      },
    ]
    expect(projectTokens(tokens, "shop").map(({ token, role }) => [token.name, role])).toEqual([
      ["grafana", "viewer"],
    ])
  })
})

describe("the list", () => {
  it("starts with what expires first and ends with what has no recorded expiry", () => {
    const token = (name: string, expiresAt?: string) => ({ name, projects: [], expiresAt })
    const tokens = [
      token("unknown"),
      token("later", "2027-08-22T00:00:00Z"),
      token("ended", "2026-10-24T00:00:00Z"),
    ]
    expect(sortTokens(tokens).map(({ name }) => name)).toEqual(["ended", "later", "unknown"])
  })
})

describe("the kubeconfig of a new token", () => {
  const jwt = `eyJ${"a".repeat(900)}.b-_c`
  const kubeconfig = `apiVersion: v1
kind: Config
clusters:
  - name: zeabur
    cluster:
      server: ''
      certificate-authority-data: LS0t
users:
  - name: ci
    user:
      token: ${jwt}
`

  it("takes the address the person gives and keeps the rest", () => {
    expect(serverOf(kubeconfig)).toBe("")
    const filled = withServer(kubeconfig, "https://203.0.113.10:6443")
    expect(serverOf(filled)).toBe("https://203.0.113.10:6443")
    expect(filled).toContain(`token: ${jwt}\n`)
    expect(filled).toContain("certificate-authority-data: LS0t")
  })

  it("takes only an https address", () => {
    expect(validAddress("https://203.0.113.10:6443")).toBe(true)
    expect(validAddress("http://203.0.113.10:6443")).toBe(false)
    expect(validAddress("203.0.113.10:6443")).toBe(false)
  })
})
