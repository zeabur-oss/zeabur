import { describe, expect, test } from "bun:test"

import {
  builtName,
  createImageService,
  hasTag,
  hostPlaceholder,
  hostProblem,
  imageChange,
  imageOptions,
  imageProblem,
  nameFromImage,
  newImageService,
  envVariables,
  portProblem,
  servedPortProblem,
  rightsOf,
  serviceNameProblem,
  suggestedHost,
  generatedHost,
  type ImageService,
} from "@/model/image-service"

const form = (patch: Partial<ImageService>): ImageService => ({
  ...newImageService(),
  image: "ghcr.io/acme/web:1.4",
  name: "web",
  ...patch,
})

describe("names", () => {
  test("come from the image's last segment, without tag or digest, past those taken", () => {
    expect(nameFromImage("ghcr.io/acme/Web_App:1.4", [])).toBe("web-app")
    expect(nameFromImage("nginx@sha256:abc", ["nginx"])).toBe("nginx-2")
    expect(nameFromImage("redis", ["redis", "redis-2"])).toBe("redis-3")
    expect(nameFromImage("ghcr.io/acme/9lives", [])).toBe("lives")
    expect(nameFromImage("", [])).toBe("app")
  })

  test("a tag or digest is noticed, and a registry port is not a tag", () => {
    expect(hasTag("nginx")).toBe(false)
    expect(hasTag("localhost:5000/web")).toBe(false)
    expect(hasTag("localhost:5000/web:2")).toBe(true)
    expect(hasTag("web@sha256:abc")).toBe(true)
  })

  test("fields are checked", () => {
    expect(imageProblem(" ")).toBe("empty")
    expect(imageProblem("ghcr.io/acme/web:V1")).toBeUndefined()
    expect(imageProblem("ghcr.io/acme/web-:1")).toBe("invalid")
    expect(imageProblem("acme/web..api:1")).toBe("invalid")
    expect(imageProblem("acme/web___api:1")).toBe("invalid")
    expect(imageProblem("registry.test:5000/a__b---c.d_e:RC-1")).toBeUndefined()
    expect(imageProblem("web app")).toBe("invalid")
    expect(serviceNameProblem("web", ["web"])).toBe("taken")
    expect(serviceNameProblem("Web", [])).toBe("invalid")
    expect(portProblem("")).toBeUndefined()
    expect(portProblem("8080")).toBeUndefined()
    expect(portProblem("70000")).toBe("invalid")
    expect(hostProblem("web-shop.apps.example.com")).toBeUndefined()
    expect(hostProblem("https://web.example.com")).toBe("invalid")
    expect(suggestedHost("web", "shop", "apps.example.com")).toBe("web-shop.apps.example.com")
    expect(suggestedHost("web", "shop", undefined)).toBe("")
    expect(suggestedHost("web", "untitled-5", "172-238-20-4.sslip.io")).toBe(
      "web-untitled-5.172-238-20-4.sslip.io",
    )
  })

  test("a built service is named after its source, else web, so the host shows from the start", () => {
    expect(builtName("", [])).toBe("web")
    expect(builtName("", ["web"])).toBe("web-2")
    expect(builtName("blog", [])).toBe("blog")
    expect(suggestedHost(builtName("", []), "shop", "apps.example.com")).toBe(
      "web-shop.apps.example.com",
    )
  })

  test("an empty host field shows the shape the suffix gives, or the example without one", () => {
    expect(hostPlaceholder("shop", "apps.example.com")).toBe("<name>-shop.apps.example.com")
    expect(hostPlaceholder("shop", undefined)).toBe("web.example.com")
  })
})

describe("variables", () => {
  test("are read from .env lines, quotes and export dropped, the last one kept", () => {
    expect(envVariables('# c\nexport A=1\nB="two words"\nA=3\nnot a line\n1X=2')).toEqual({
      variables: [
        { name: "B", value: "two words" },
        { name: "A", value: "3" },
      ],
      bad: [5, 6],
    })
  })

  test("a comment after a value is not part of it, and a quoted value may span lines", () => {
    expect(envVariables('A=true # note\nKEY="one\ntwo"').variables).toEqual([
      { name: "A", value: "true" },
      { name: "KEY", value: "one\ntwo" },
    ])
  })
})

describe("the change", () => {
  test("only an image is a worker: no port, no host", () => {
    const change = imageChange(form({ publicUrl: true, host: "web.example.com" }))
    expect(change.port).toBeUndefined()
    expect(change.host).toBeUndefined()
    expect(change.image).toBe("ghcr.io/acme/web:1.4")
  })

  test("a public URL has its host, and needs a port", () => {
    const change = imageChange(form({ port: "8080", publicUrl: true, host: " web.example.com " }))
    expect(change.port).toBe(8080)
    expect(change.host).toBe("web.example.com")
    expect(imageChange(form({ port: "8080" })).host).toBeUndefined()
  })

  test("a Secret key stays a reference", () => {
    const variables = [
      { name: "A", value: "1" },
      { name: "DATABASE_URL", valueFrom: { secretKeyRef: { name: "postgres-app", key: "uri" } } },
    ]
    expect(imageChange(form({ variables })).variables).toEqual(variables)
  })

  test("a start command goes along when one is typed", () => {
    expect(imageChange(form({}))).not.toHaveProperty("startCommand")
    const start = { ...newImageService().start, line: 'echo "$(date)"\nexec npm start' }
    expect(imageChange(form({ start })).startCommand).toEqual({ type: "shell", line: start.line })
  })

  test("the form is one createImageService change", () => {
    expect(createImageService(form({ port: "80" }))).toEqual([
      { op: "createImageService", ...imageChange(form({ port: "80" })) },
    ])
  })

  test("a new image service is Compatible: root may run", () => {
    expect(newImageService().security).toBe("baseline")
    expect(imageChange(form({})).security).toBe("baseline")
  })
})

describe("rights", () => {
  test("a denied kind hides its part; unknown offers it", () => {
    const rights = rightsOf({
      items: [
        {
          group: "networking.k8s.io",
          resource: "ingresses",
          access: { allowed: false, denied: true },
        },
        { group: "", resource: "secrets", access: { allowed: false } },
      ],
    })
    expect(imageOptions(rights)).toEqual({
      deploy: true,
      port: true,
      publicUrl: false,
      secrets: true,
      volume: true,
    })
  })
})

describe("generatedHost", () => {
  test("offers the generated address an existing service does not have yet", () => {
    expect(
      generatedHost("web", "shop", ["apps.example.com"], ["shop.example.com", undefined]),
    ).toBe("web-shop.apps.example.com")
  })
  test("offers nothing once the service has it, or without an application domain", () => {
    expect(generatedHost("web", "shop", ["apps.example.com"], ["web-shop.apps.example.com"])).toBe(
      "",
    )
    expect(generatedHost("web", "shop", undefined, [])).toBe("")
  })
})

test("a service on the internet needs a port", () => {
  expect(servedPortProblem("", true)).toBe("missing")
  expect(servedPortProblem("", false)).toBeUndefined()
  expect(servedPortProblem("70000", true)).toBe("invalid")
})

test("the service port and runtime PORT agree", () => {
  const variables = [{ name: "PORT", value: "3000" }]
  expect(servedPortProblem("8080", false, variables)).toBe("mismatch")
  expect(servedPortProblem("3000", false, variables)).toBeUndefined()
  expect(servedPortProblem("", false, variables)).toBeUndefined()
  expect(
    servedPortProblem("8080", false, [
      { name: "PORT", valueFrom: { secretKeyRef: { name: "env", key: "port" } } },
    ]),
  ).toBeUndefined()
  expect(
    servedPortProblem("8080", false, [{ name: "PORT", value: "$(HTTP_PORT)", expands: true }]),
  ).toBeUndefined()
})
