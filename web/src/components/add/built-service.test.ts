import { describe, expect, test } from "bun:test"

import { resolveBuilt, type Choices, type FoundFiles } from "@/components/add/built-service"
import { builtProblems, newGitService, outputDirIn, type GitService } from "@/model/git-service"
import { envVariables } from "@/model/image-service"

const untouched: Choices = {
  named: false,
  methoded: false,
  ported: false,
  hosted: false,
  published: false,
  securitySet: false,
}

const options = { deploy: true, port: true, publicUrl: true, secrets: true, volume: true }

const resolve = ({
  form = {},
  choices = {},
  found = { dockerfile: false },
  suffix,
  buildEnv = "",
}: {
  form?: Partial<GitService>
  choices?: Partial<Choices>
  found?: FoundFiles
  suffix?: string
  buildEnv?: string
} = {}) =>
  resolveBuilt(
    { ...newGitService(), ...form },
    { ...untouched, ...choices },
    {
      project: "shop",
      suggested: "web",
      found,
      options,
      suffix,
      env: envVariables(""),
      buildEnv: envVariables(buildEnv),
    },
  )

describe("how Zeabur builds what it found", () => {
  test("only runtime variables have to match the service port", () => {
    const { resolved } = resolve()
    const options = { taken: [], badEnv: false, badBuildEnv: false }
    const { variables } = envVariables("PORT=3000")
    expect(builtProblems({ ...resolved, variables }, options).port).toBe("mismatch")
    expect(builtProblems({ ...resolved, buildVariables: variables }, options).port).toBeUndefined()
  })

  test("a Dockerfile is built, on the first port it declares", () => {
    const built = resolve({ found: { dockerfile: true, ports: [3000, 9090] } })
    expect(built).toMatchObject({
      automatic: true,
      method: "dockerfile",
      port: "3000",
      portUnknown: false,
    })
  })

  test("a folder without one is built by Railpack, on the port Zeabur sets", () => {
    expect(resolve()).toMatchObject({
      automatic: true,
      method: "railpack",
      port: "8080",
      portUnknown: false,
    })
  })

  test("a Dockerfile that declares no port leaves the port to the person", () => {
    expect(resolve({ found: { dockerfile: true, ports: [] } })).toMatchObject({
      port: "",
      portUnknown: true,
    })
  })

  test("files Zeabur could not read leave the method to the person", () => {
    expect(resolve({ found: {} })).toMatchObject({ automatic: false, method: "railpack" })
  })

  test("the person's method wins over the Dockerfile", () => {
    const found = { dockerfile: true, ports: [3000] }
    const built = resolve({ found, choices: { methoded: true }, form: { method: "railpack" } })
    expect(built).toMatchObject({ automatic: false, method: "railpack", port: "8080" })
  })

  test("another Dockerfile's port is not the one Zeabur read", () => {
    const built = resolve({
      found: { dockerfile: true, ports: [3000] },
      choices: { methoded: true },
      form: { method: "dockerfile", dockerfile: "docker/Dockerfile.prod" },
    })
    expect(built).toMatchObject({ port: "", portUnknown: true })
  })
})

describe("the output folder of a static website", () => {
  const names = (env: { name: string; value: string }[]) => env.map((v) => `${v.name}=${v.value}`)
  const rules = { taken: [], badEnv: false, badBuildEnv: false }
  const byHand = "NPM_TOKEN=t\nRAILPACK_SPA_OUTPUT_DIR=build"

  test("typed by hand as a build variable, it shows in the field and is sent as typed", () => {
    const { resolved } = resolve({ buildEnv: byHand })
    expect(outputDirIn(resolved.buildVariables)).toBe("build")
    expect(names(resolved.buildVariables)).toEqual(byHand.split("\n"))
  })

  test("typed by hand as a build variable, it never stops the service", () => {
    const buildEnv = "RAILPACK_SPA_OUTPUT_DIR=/app/my site"
    const { resolved } = resolve({ buildEnv })
    expect(builtProblems(resolved, rules).outputDir).toBeUndefined()
    expect(names(resolved.buildVariables)).toEqual([buildEnv])
  })

  test("the field replaces the variable typed by hand, and emptied removes it", () => {
    const typed = resolve({ buildEnv: byHand, form: { outputDir: "./out/" } }).resolved
    expect(names(typed.buildVariables)).toEqual([
      "NPM_TOKEN=t",
      "RAILPACK_SPA_OUTPUT_DIR=out",
      "RAILPACK_STATIC_FILE_ROOT=out",
    ])
    const emptied = resolve({ buildEnv: byHand, form: { outputDir: "" } }).resolved
    expect(names(emptied.buildVariables)).toEqual(["NPM_TOKEN=t"])
  })

  test("goes to Railpack only", () => {
    const form = { outputDir: "../out" }
    const railpack = resolve({ form }).resolved
    expect(builtProblems(railpack, rules).outputDir).toBe("invalid")
    const dockerfile = resolve({ form, found: { dockerfile: true } }).resolved
    expect(builtProblems(dockerfile, rules).outputDir).toBeUndefined()
    expect(dockerfile.buildVariables).toEqual([])
  })
})

describe("the public domain of a Git or folder service", () => {
  test("starts on with the host filled in when the cluster has a domain suffix", () => {
    const built = resolve({ suffix: "apps.example.com" })
    expect(built.publicUrl).toBe(true)
    expect(built.host).toContain("apps.example.com")
  })

  test("starts off when the cluster has no domain suffix, so nothing asks for a host", () => {
    expect(resolve().publicUrl).toBe(false)
  })

  test("follows the switch once the person turns it on or off", () => {
    const choices = { published: true }
    expect(resolve({ choices, form: { publicUrl: true } }).publicUrl).toBe(true)
    expect(
      resolve({ choices, form: { publicUrl: false }, suffix: "apps.example.com" }).publicUrl,
    ).toBe(false)
  })
})

describe("the security profile of an agent build", () => {
  const agent = (dockerfile?: boolean) =>
    resolve({ found: { dockerfile }, choices: { methoded: true }, form: { method: "agent" } })
      .security

  test("starts Strict when the agent writes the Dockerfile", () => {
    expect(agent(false)).toBe("restricted")
  })

  test("starts Compatible when the folder has a Dockerfile the agent builds as it is", () => {
    expect(agent(true)).toBe("baseline")
  })

  test("starts Compatible when Zeabur could not see the files", () => {
    expect(agent()).toBe("baseline")
  })
})
