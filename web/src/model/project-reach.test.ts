import { expect, test } from "bun:test"

import { oneChangeEach, otherPolicies, reachEdit, reachOf } from "@/model/project-reach"

const none = { policies: [], projectPolicy: false, allowedNamespaces: [] }
const some = {
  policies: ["zeabur-project", "zeabur-allow-from-blog", "tools", "only-web"],
  projectPolicy: true,
  allowedNamespaces: [
    { namespace: "blog", policy: "zeabur-allow-from-blog" },
    { namespace: "ci", policy: "tools" },
    { namespace: "ops", policy: "tools" },
  ],
}

test("a project says who can connect, and which rules it does not decide", () => {
  expect(reachOf(none)).toEqual({ closed: false, from: [] })
  expect(reachOf(some)).toEqual({ closed: true, from: ["blog", "ci", "ops"] })
  // The policy of one project isolates every replica by itself.
  expect(reachOf({ ...some, projectPolicy: false }).closed).toBe(true)
  expect(otherPolicies(some)).toEqual(["only-web"])
})

test("closing a project isolates it and lets in what is ticked", () => {
  expect(reachEdit(none, { closed: true, from: ["blog", "ci"] })).toEqual({
    isolate: true,
    remove: [],
    allow: ["blog", "ci"],
  })
})

test("opening a project removes every rule that keeps others out, and no other rule", () => {
  expect(reachEdit(some, { closed: false, from: ["blog"] })).toEqual({
    isolate: false,
    remove: ["zeabur-project", "zeabur-allow-from-blog", "tools"],
    allow: [],
  })
})

test("a rule for several projects keeps letting the others in when one goes", () => {
  expect(reachEdit(some, { closed: true, from: ["blog", "ci"] })).toEqual({
    isolate: false,
    remove: ["tools"],
    allow: ["ci"],
  })
  expect(reachEdit(some, reachOf(some))).toEqual({ isolate: false, remove: [], allow: [] })
})

test("a policy that is removed and made again under its name is edited", () => {
  const resource = { group: "networking.k8s.io", version: "v1", resource: "networkpolicies" }
  const remove = (name: string) => ({ op: "delete" as const, resource, name })
  const make = (name: string) => ({
    op: "create" as const,
    object: { apiVersion: "networking.k8s.io/v1", kind: "NetworkPolicy", metadata: { name } },
  })
  const [blog, ci] = ["zeabur-allow-from-blog", "zeabur-allow-from-ci"]
  expect(oneChangeEach([remove(blog), remove("tools"), make(blog), make(ci)])).toEqual([
    { op: "edit", resource, name: blog, yaml: JSON.stringify(make(blog).object) },
    remove("tools"),
    make(ci),
  ])
})
