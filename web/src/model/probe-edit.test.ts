import { expect, test } from "bun:test"

import { numbered, probeEdit, probeProblems, probeValues, templateProbe } from "@/model/probe-edit"

const release = {
  spec: {
    containers: [
      {
        name: "web",
        readinessProbe: { httpGet: { path: "/healthz", port: "http" }, periodSeconds: 5 },
        livenessProbe: { exec: { command: ["sh", "-c", "a && b"] } },
      },
    ],
  },
}
const read = (kind: "readiness" | "liveness" | "startup") => {
  const values = templateProbe(release, "web", kind)
  if (!values) throw new Error("the release has a pod template")
  return values
}

const ports = [{ name: "http", port: 8080, protocol: "TCP" }]

test("an edit names only the fields that changed", () => {
  const web = numbered(read("readiness"), ports)
  expect(probeEdit(web, { ...web })).toBeUndefined()
  expect(probeEdit(web, { ...web, path: "/ready" })).toEqual({
    set: { httpGet: { path: "/ready" } },
  })
  expect(probeEdit(web, { ...web, failureThreshold: "5" })).toEqual({
    set: { failureThreshold: 5 },
  })
  // A field that another kind of check uses is not an edit of this one.
  expect(probeEdit(web, { ...web, command: "true" })).toBeUndefined()
  // An emptied timing goes back to what Kubernetes uses.
  expect(probeEdit(web, { ...web, periodSeconds: "" })).toEqual({ set: { periodSeconds: 10 } })
})

test("a command is edited as one line and sent as its arguments", () => {
  const check = read("liveness")
  expect(check.command).toBe("sh -c 'a && b'")
  expect(probeEdit(check, { ...check, periodSeconds: "20" })).toEqual({
    set: { periodSeconds: 20 },
  })
  expect(probeEdit(check, { ...check, command: 'sh -c "a && c"' })).toEqual({
    set: { exec: { command: ["sh", "-c", "a && c"] } },
  })
})

test("another kind of check is sent whole, without the timings that stay", () => {
  const web = numbered(read("readiness"), ports)
  expect(probeEdit(web, { ...web, handler: "tcpSocket" })).toEqual({
    set: { tcpSocket: { port: 8080 } },
  })
  expect(probeEdit(web, { ...web, handler: "none" })).toEqual({ set: null })
  const off = read("startup")
  expect(probeEdit(off, { ...off, handler: "httpGet", port: "80" })).toEqual({
    set: { httpGet: { path: "/", port: 80 } },
  })
})

test("a check reads the same from the project document and from a planned object", () => {
  expect(
    probeValues({ handler: "httpGet", path: "/healthz", port: "http", periodSeconds: 5 }),
  ).toEqual(read("readiness"))
  expect(probeValues({ handler: "exec", command: ["sh", "-c", "a && b"] })).toEqual(
    read("liveness"),
  )
  expect(probeValues(undefined)).toEqual(read("startup"))
})

test("a check that is not set is off, and a release that does not read is not", () => {
  expect(read("startup").handler).toBe("none")
  expect(templateProbe({ spec: {} }, "web", "startup")).toBeUndefined()
})

test("only the fields the check uses are held against it", () => {
  const off = read("startup")
  const wrong = (values: Partial<typeof off>) =>
    Object.entries(probeProblems({ ...off, ...values }))
      .filter(([, problem]) => problem)
      .map(([field]) => field)
  expect(wrong({ port: "http" })).toEqual([])
  expect(wrong({ handler: "tcpSocket", port: "http" })).toEqual(["port"])
  expect(probeProblems({ ...off, handler: "exec" }).command).toBe("missing")
  expect(probeProblems({ ...off, handler: "exec", command: "sh -c 'a" }).command).toBe("unclosed")
  expect(wrong({ handler: "grpc", port: "50051", periodSeconds: "0" })).toEqual(["periodSeconds"])
})
