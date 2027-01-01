import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { branchOf, sourceContainer, type Build } from "@/model/builds"
import {
  branchProblem,
  buildProfile,
  defaultPort,
  derivedMethod,
  dockerfileAt,
  createGitService,
  gitChange,
  gitNeeds,
  gitSourceChange,
  gitInstallation,
  gitSourceOf,
  buildOptionsChange,
  buildOptionsOf,
  newGitService,
  newGitSource,
  otherVariables,
  outputDirProblem,
  outputDirSecret,
  pathProblem,
  repositoryProblems,
  urlProblem,
  withPathsOf,
  type GitNeeds,
  type GitService,
} from "@/model/git-service"
import { build as buildOf, capability, container, service as serviceOf } from "@/test/fixtures"

/** The repository a change's Build reads. */
const source = (change: Schemas.BuiltServiceChange) =>
  change.build.source as Extract<Schemas.BuildSource, { type: "git" }>

const form = (patch: Partial<GitService>): GitService => ({
  ...newGitService(),
  url: "https://github.com/acme/site",
  name: "site",
  port: "3000",
  publicUrl: false,
  ...patch,
})

describe("the branch and folders of a repository", () => {
  test("review waits until the server has read this very address", () => {
    const read = { current: true, answered: true, refused: false, failed: false }
    expect(urlProblem(" ", read)).toBe("empty")
    expect(urlProblem("git@github.com:acme/site.git", read)).toBeUndefined()
    expect(urlProblem("git@github.com:acme/site.git", { ...read, current: false })).toBe("pending")
    expect(urlProblem("git@github.com:acme/site.git", { ...read, answered: false })).toBe("pending")
    expect(
      urlProblem("github.com/acme/site", { ...read, answered: false, refused: true, failed: true }),
    ).toBe("invalid")
    expect(
      urlProblem("git@github.com:acme/site.git", { ...read, answered: false, failed: true }),
    ).toBe("unread")
  })

  test("an address with a user name or password is refused before it is read", () => {
    const unasked = { current: false, answered: false, refused: false, failed: false }
    for (const url of [
      "https://ada:secret@github.com/acme/site",
      "https://secret@github.com/acme/site",
      "ssh://git:secret@github.com/acme/site",
    ])
      expect(urlProblem(url, unasked)).toBe("invalid")
    for (const url of ["ssh://git@github.com:22/acme/site", "https://git.example.com:8443/a/b"])
      expect(urlProblem(url, unasked)).toBe("pending")
  })

  test("branches and folders are checked as Git takes them", () => {
    expect(branchProblem("main")).toBeUndefined()
    expect(branchProblem("release/1.2")).toBeUndefined()
    expect(branchProblem("")).toBeUndefined()
    expect(branchProblem("a..b")).toBe("invalid")
    expect(pathProblem("")).toBeUndefined()
    expect(pathProblem("./apps/web/")).toBeUndefined()
    expect(pathProblem("docker/Dockerfile.prod")).toBeUndefined()
    expect(pathProblem("../etc")).toBe("invalid")
    expect(pathProblem("apps/.cache")).toBe("invalid")
  })
})

describe("a Build's options", () => {
  const build = buildOf({ name: "site", contextDir: "apps/web" })
  const options = buildOptionsOf(build)

  test("the values the Build has make no change", () => {
    expect(buildOptionsChange(build, options)).toBeUndefined()
    expect(buildOptionsChange(build, { ...options, directory: "./apps/web/" })).toBeUndefined()
  })

  test("a removed variable that is set again is only set", () => {
    const set = [{ name: "A", value: "new" }]
    expect(
      buildOptionsChange(build, {
        ...options,
        dockerfile: "/a/Dockerfile",
        removed: ["A", "B"],
        set,
      }),
    ).toEqual({
      op: "buildOptions",
      build: "site",
      contextDir: "apps/web",
      dockerfile: "a/Dockerfile",
      env: [
        { op: "remove", name: "B" },
        { op: "set", name: "A", value: "new" },
      ],
    })
  })
})

describe("the output folder of a static website", () => {
  const spa = "RAILPACK_SPA_OUTPUT_DIR"
  const root = "RAILPACK_STATIC_FILE_ROOT"
  const inSecret = (name: string) => ({ name, secretName: "site-build-env", key: name })
  const change = (build: Build, options: Partial<Parameters<typeof buildOptionsChange>[1]>) =>
    buildOptionsChange(build, { ...buildOptionsOf(build), ...options })?.env

  test("is a path as the root directory, and may be in a folder that starts with a dot", () => {
    for (const path of ["", "dist", "./apps/web/dist/", ".vitepress/dist", "docs/.vitepress/dist"])
      expect(outputDirProblem(path), path).toBeUndefined()
    for (const path of ["../dist", "dist/..", "a/./b", "my site", "a//b"])
      expect(outputDirProblem(path), path).toBe("invalid")
  })

  test("is set for a project with a package.json and for one without", () => {
    expect(change(buildOf(), { outputDir: { was: "", now: "./out/" } })).toEqual([
      { op: "set", name: spa, value: "out" },
      { op: "set", name: root, value: "out" },
    ])
  })

  test("can be the root directory itself", () => {
    for (const now of [".", "./"]) {
      expect(outputDirProblem(now), now).toBeUndefined()
      expect(change(buildOf(), { outputDir: { was: "", now } }), now).toEqual([
        { op: "set", name: spa, value: "." },
        { op: "set", name: root, value: "." },
      ])
      expect(change(buildOf({ outputDir: "." }), { outputDir: { was: ".", now } })).toBeUndefined()
    }
  })

  test("emptied, its variables go and the others stay", () => {
    const build = buildOf({ env: [inSecret("NPM_TOKEN"), inSecret(root)] })
    expect(change(build, { outputDir: { was: "out", now: " " } })).toEqual([
      { op: "remove", name: root },
    ])
  })

  test("the folder the Build has makes no change", () => {
    const build = buildOf({ outputDir: "out", env: [{ name: spa }] })
    expect(
      buildOptionsChange(build, {
        ...buildOptionsOf(build),
        outputDir: { was: "out", now: "out/" },
      }),
    ).toBeUndefined()
  })

  test("the field wins over the same variable typed by hand", () => {
    const set = [
      { name: spa, value: "typed" },
      { name: "A", value: "1" },
    ]
    expect(change(buildOf(), { set, outputDir: { was: "", now: "out" } })).toEqual([
      { op: "set", name: "A", value: "1" },
      { op: "set", name: spa, value: "out" },
      { op: "set", name: root, value: "out" },
    ])
  })

  test("is read from a Secret only when the Build does not hold it, and only for Railpack", () => {
    const env = [inSecret("NPM_TOKEN"), inSecret(root)]
    expect(outputDirSecret(buildOf({ env }))).toEqual({ secret: "site-build-env", key: root })
    expect(outputDirSecret(buildOf({ env, outputDir: "out" }))).toBeUndefined()
    expect(outputDirSecret(buildOf({ env, builder: "dockerfile" }))).toBeUndefined()
    expect(outputDirSecret(buildOf({ env: [inSecret("NPM_TOKEN")] }))).toBeUndefined()
  })

  test("has its own field, so Railpack's build variables leave it out", () => {
    const env = [inSecret("NPM_TOKEN"), inSecret(spa)]
    expect(otherVariables(buildOf({ env })).map((v) => v.name)).toEqual(["NPM_TOKEN"])
    expect(otherVariables(buildOf({ env, builder: "dockerfile" }))).toEqual(env)
  })
})

describe("a Git source for a running service", () => {
  test("names the workload and reads the repository as a new Git service does", () => {
    const change = gitSourceChange(
      {
        ...newGitSource("dockerfile"),
        url: " git@github.com:acme/site.git ",
        branch: "main",
        directory: "./web/",
        access: "deployKey",
      },
      { kind: "Deployment", name: "site" },
    )
    expect(change).toEqual({
      op: "setBuild",
      workload: { kind: "Deployment", name: "site" },
      build: {
        source: {
          type: "git",
          url: "git@github.com:acme/site.git",
          branch: "main",
          access: { type: "deployKey" },
        },
        method: "dockerfile",
        directory: "web",
      },
    })
  })
})

describe("changing a Git service's source", () => {
  const build = (patch: Partial<Build>) =>
    buildOf({
      name: "site",
      archive: false,
      builder: "railpack",
      gitUrl: "https://github.com/acme/site.git",
      gitRef: "HEAD",
      env: [],
      ...patch,
    })
  const workload = { kind: "Deployment", name: "site" } as const

  test("a branch change keeps the App installation without a grant list", () => {
    const current = gitSourceOf(build({ access: "githubApp", installationId: 42 }))
    const installationId = gitInstallation(current, current.url)
    expect(
      gitSourceChange({ ...current, branch: "dev", installationId }, workload, "site"),
    ).toMatchObject({
      build: { source: { branch: "dev", access: { type: "githubApp", installationId: 42 } } },
    })
    expect(gitInstallation(current, "https://github.com/acme/other")).toBeUndefined()
  })

  test("the form starts from the Build, and sent unchanged reads the same repository", () => {
    const current = build({
      builder: "dockerfile",
      gitRef: "release/1.2",
      contextDir: "apps/web",
      dockerfile: "docker/Dockerfile",
    })
    expect(gitSourceChange(gitSourceOf(current), workload, "site")).toEqual({
      op: "setBuild",
      workload,
      container: "site",
      build: {
        source: {
          type: "git",
          url: "https://github.com/acme/site.git",
          branch: "release/1.2",
          access: { type: "public" },
        },
        method: "dockerfile",
        directory: "apps/web",
        dockerfile: "docker/Dockerfile",
      },
    })
  })

  test("the paths sent are the Build's as they are now, not as the form found them", () => {
    const form = {
      ...gitSourceOf(build({ contextDir: "old" })),
      branch: "dev",
    }
    const now = build({
      builder: "dockerfile",
      contextDir: "apps/web",
      dockerfile: "Dockerfile.prod",
    })
    expect(
      gitSourceChange(withPathsOf({ ...form, method: "dockerfile" }, now), workload),
    ).toMatchObject({
      build: {
        source: { branch: "dev" },
        directory: "apps/web",
        dockerfile: "Dockerfile.prod",
      },
    })
    expect(withPathsOf(form, undefined)).toBe(form)
  })

  test("the default branch stays the default", () => {
    expect(gitSourceOf(build({ gitRef: "HEAD", resolvedRef: "refs/heads/main" })).branch).toBe("")
    expect(gitSourceOf(build({ gitRef: "refs/heads/dev" })).branch).toBe("dev")
  })

  test("an SSH address keeps its deploy key; HTTPS credentials take a token typed again", () => {
    const ssh = gitSourceOf(
      build({
        gitUrl: "git@github.com:acme/site.git",
        credentials: { name: "site-git", own: true },
        access: "deployKey",
      }),
    )
    expect(ssh.access).toBe("deployKey")
    expect(gitSourceChange(ssh, workload)).toMatchObject({
      build: {
        source: {
          url: "git@github.com:acme/site.git",
          access: { type: "deployKey" },
        },
      },
    })
    const token = gitSourceOf(
      build({ credentials: { name: "site-git", own: true }, access: "token" }),
    )
    expect(token).toMatchObject({ access: "token", token: "" })
    expect(repositoryProblems(token, { url: undefined, hostChecked: true }).token).toBe(true)
  })

  test("an uploaded folder's Build starts an empty repository with its paths and method", () => {
    expect(
      gitSourceOf(
        build({
          archive: true,
          gitUrl: null,
          builder: "dockerfile",
          contextDir: "web",
        }),
      ),
    ).toMatchObject({
      url: "",
      method: "dockerfile",
      directory: "web",
      access: "public",
    })
  })

  test("the change goes to the container that runs the Build's image", () => {
    const service = serviceOf({
      buildSources: { site: { build: "site", candidates: ["site"], reason: "repository" } },
      containers: [
        container({ name: "migrate", image: "zot:5000/shop/site:1", init: true }),
        container({ name: "proxy", image: "nginx:1" }),
        container({ name: "site", image: "zot:5000/shop/site:1" }),
      ],
    })
    expect(sourceContainer(service, build({ repository: "zot:5000/shop/site" }))).toBe("site")
    expect(sourceContainer(service, undefined)).toBe("proxy")
  })

  test("a Build that only an init container runs offers no source change", () => {
    const service = serviceOf({
      buildSources: { migrate: { build: "site", candidates: ["site"], reason: "repository" } },
      containers: [
        container({ name: "migrate", image: "zot:5000/shop/migrate:1", init: true }),
        container({ name: "proxy", image: "nginx:1" }),
      ],
    })
    expect(sourceContainer(service, build({ repository: "zot:5000/shop/migrate" }))).toBeUndefined()
  })
})

describe("the change", () => {
  test("a public repository builds from its default branch, with the port and no host", () => {
    expect(gitChange(form({ branch: "  " }))).toEqual({
      name: "site",
      port: 3000,
      variables: [],
      security: "restricted",
      build: {
        source: {
          type: "git",
          url: "https://github.com/acme/site",
          access: { type: "public" },
        },
        method: "railpack",
        buildVariables: [],
      },
    })
    expect(source(gitChange(form({ branch: " release/1.2 " }))).branch).toBe("release/1.2")
  })

  test("a token is trimmed; paths are cleaned; a Dockerfile only for a Dockerfile build", () => {
    const change = gitChange(
      form({
        access: "token",
        username: "x-access-token",
        token: " ghp_1 ",
        directory: "./apps/web/",
        method: "dockerfile",
        dockerfile: "./docker/Dockerfile.prod",
        port: "",
      }),
    )
    expect(source(change).access).toEqual({
      type: "token",
      username: "x-access-token",
      token: "ghp_1",
    })
    expect(change.build.directory).toBe("apps/web")
    expect(change.build.dockerfile).toBe("docker/Dockerfile.prod")
    expect(change.port).toBeUndefined()
    expect(gitChange(form({ dockerfile: "x" })).build.dockerfile).toBeUndefined()
  })

  test("a deploy key sends the host's lines only when the form holds some", () => {
    const lines = "[git.example.com]:2222 ssh-ed25519 AAAA"
    expect(source(gitChange(form({ access: "deployKey", knownHosts: " " }))).access).toEqual({
      type: "deployKey",
    })
    const other = form({
      url: "ssh://git@git.example.com:2222/acme/site.git",
      access: "deployKey",
      knownHosts: lines,
    })
    expect(source(gitChange(other)).access).toEqual({
      type: "deployKey",
      knownHosts: lines,
    })
  })

  test("a repository picked from the GitHub App names its installation", () => {
    expect(source(gitChange(form({ access: "githubApp", installationId: 4242 }))).access).toEqual({
      type: "githubApp",
      installationId: 4242,
    })
  })

  test("Railpack builds are Strict and Dockerfile builds Compatible", () => {
    expect(newGitService().security).toBe("restricted")
    expect(buildProfile("railpack", false)).toBe("restricted")
    expect(buildProfile("dockerfile", true)).toBe("baseline")
  })

  test("a public URL sends its host; a new service listens on 8080", () => {
    const fresh = {
      ...newGitService(),
      url: "https://github.com/acme/site",
      name: "site",
    }
    const change = gitChange({ ...fresh, host: " site.example.com " })
    expect(change.port).toBe(8080)
    expect(change.host).toBe("site.example.com")
    const background = gitChange({ ...fresh, port: "", publicUrl: false })
    expect(background.port).toBeUndefined()
    expect(background.host).toBeUndefined()
  })

  test("a start command goes along when one is typed", () => {
    expect(gitChange(form({}))).not.toHaveProperty("startCommand")
    const start = { ...newGitService().start, type: "program" as const, args: "--title 'My shop'" }
    expect(gitChange(form({ start })).startCommand).toEqual({
      type: "program",
      command: [],
      args: ["--title", "My shop"],
    })
  })

  test("the form is one createBuiltService change", () => {
    expect(createGitService(form({}))).toEqual([
      { op: "createBuiltService", ...gitChange(form({})) },
    ])
  })
})

describe("what the cluster lacks", () => {
  const builder = { id: "zeabur-builder", name: "Zeabur Builder" }
  const keel = { id: "keel", name: "Keel" }
  const noKeel = capability({ name: "image-updates", existing: false, install: keel })
  const keelUnsupported = capability({ name: "image-updates", existing: false, install: null })
  const zot = "zot.zot.svc:5000"
  const cases: [
    string,
    "installed" | "not-installed" | undefined,
    Schemas.Capability[] | undefined,
    string | undefined,
    GitNeeds | undefined,
  ][] = [
    [
      "Builder, which brings zot, and Keel, all at once",
      "not-installed",
      [noKeel],
      zot,
      {
        install: [builder, keel],
        keelUnavailable: false,
        registrySetting: false,
      },
    ],
    [
      "the Builder alone",
      "not-installed",
      [],
      zot,
      { install: [builder], keelUnavailable: false, registrySetting: false },
    ],
    [
      "the registry setting, which no component gives",
      "installed",
      [],
      "",
      { install: [], keelUnavailable: false, registrySetting: true },
    ],
    [
      "Keel, with another registry",
      "installed",
      [noKeel],
      "ghcr.io/acme",
      { install: [keel], keelUnavailable: false, registrySetting: false },
    ],
    [
      "Keel that this Kubernetes version cannot install, so nothing opens it",
      "installed",
      [keelUnsupported],
      zot,
      { install: [], keelUnavailable: true, registrySetting: false },
    ],
    ["nothing with a configured registry", "installed", [], "harbor.example.com", undefined],
    ["nothing while unknown", undefined, undefined, undefined, undefined],
  ]
  test.each(cases)("%s", (_, builds, capabilities, registry, needs) => {
    const read = builds && {
      error: builds === "installed" ? undefined : { code: 404, reason: "NotFound", message: "" },
      component: builder,
    }
    expect(gitNeeds({ builds: read, capabilities, registry })).toEqual(needs)
  })
})

describe("the Builds tab", () => {
  const build = (patch: Partial<Build>) =>
    buildOf({ name: "site", gitRef: "HEAD", resolvedRef: null, problem: null, ...patch })
  test("shows the branch the default branch resolved to, or none before it resolves", () => {
    expect(branchOf(build({ resolvedRef: "refs/heads/master" }))).toBe("master")
    expect(branchOf(build({}))).toBeUndefined()
    expect(branchOf(build({ gitRef: null }))).toBeUndefined()
    expect(branchOf(build({ gitRef: "release/1.2" }))).toBe("release/1.2")
    expect(branchOf(build({ gitRef: "main", resolvedRef: "refs/heads/main" }))).toBe("main")
    expect(branchOf(build({ gitRef: "develop", resolvedRef: "refs/heads/main" }))).toBe("develop")
  })
})

describe("the Dockerfile's path", () => {
  test("is found at the Dockerfile's path inside the directory", () => {
    expect(dockerfileAt("", "")).toBe("Dockerfile")
    expect(dockerfileAt("./apps/web/", "docker/Dockerfile.prod")).toBe(
      "apps/web/docker/Dockerfile.prod",
    )
  })
})

describe("the port of a method", () => {
  test("Railpack starts at 8080; a Dockerfile starts with no network", () => {
    expect(defaultPort("railpack")).toBe("8080")
    expect(defaultPort("dockerfile")).toBe("")
  })
})

describe("the profile of an agent build", () => {
  test("is Strict when the agent writes the Dockerfile, and Compatible for the folder's own", () => {
    expect(buildProfile("agent", false)).toBe("restricted")
    expect(buildProfile("agent", true)).toBe("baseline")
  })

  test("is Compatible when the files are unknown, as the repository may have a Dockerfile", () => {
    expect(buildProfile("agent", undefined)).toBe("baseline")
  })
})

describe("the method of a folder", () => {
  test("is Dockerfile when the folder has one, until the person chooses", () => {
    expect(derivedMethod(false, "railpack", true)).toBe("dockerfile")
    expect(derivedMethod(false, "railpack", false)).toBe("railpack")
    expect(derivedMethod(true, "railpack", true)).toBe("railpack")
    expect(derivedMethod(true, "dockerfile", false)).toBe("dockerfile")
  })
})
