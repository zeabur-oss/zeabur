import { expect, test } from "bun:test"

import { numbered, probeProblems, probeRequest, templateProbe } from "@/model/probe-edit"

const release = {
  spec: {
    containers: [
      {
        name: "web",
        readinessProbe: { httpGet: { path: "/healthz", port: "http" }, periodSeconds: 5 },
        livenessProbe: { exec: { command: ["pg_isready", "-q"] } },
      },
    ],
  },
}
const read = (kind: "readiness" | "liveness" | "startup") => {
  const values = templateProbe(release, "web", kind)
  if (!values) throw new Error("the release has a pod template")
  return values
}

test("a check is read from the release and sent back as it was, with its port as a number", () => {
  const ports = [{ name: "http", port: 8080, protocol: "TCP" }]
  expect(probeRequest(numbered(read("readiness"), ports))).toEqual({
    handler: "HTTPGet",
    path: "/healthz",
    port: 8080,
    periodSeconds: 5,
  })
  expect(probeRequest(read("liveness"))).toEqual({
    handler: "Exec",
    command: ["pg_isready", "-q"],
  })
})

test("a check that is not set is off, and a release that does not read is not", () => {
  expect(probeRequest(read("startup"))).toBeNull()
  expect(templateProbe({ spec: {} }, "web", "startup")).toBeUndefined()
})

test("only the fields the check uses are held against it", () => {
  const off = read("startup")
  const wrong = (values: Partial<typeof off>) =>
    Object.entries(probeProblems({ ...off, ...values }))
      .filter(([, problem]) => problem)
      .map(([field]) => field)
  expect(wrong({ port: "http" })).toEqual([])
  expect(wrong({ handler: "TCPSocket", port: "http" })).toEqual(["port"])
  expect(wrong({ handler: "Exec" })).toEqual(["command"])
  expect(wrong({ handler: "GRPC", port: "50051", periodSeconds: "0" })).toEqual(["periodSeconds"])
})
