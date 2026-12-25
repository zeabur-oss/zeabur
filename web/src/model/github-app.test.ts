import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import {
  appName,
  connectStep,
  grantChoices,
  grantedRepository,
  nameProblem,
  projectsIn,
  repositoriesOf,
  webhookProblem,
  withProject,
} from "@/model/github-app"

describe("the cluster's GitHub App", () => {
  test("its name starts from the cluster's and fits GitHub's limit", () => {
    expect(appName(" shop-prod ")).toBe("Zeabur shop-prod")
    expect(nameProblem(appName("a".repeat(60)))).toBeUndefined()
    expect(nameProblem("  ")).toBe("empty")
    expect(nameProblem("x".repeat(35))).toBe("long")
  })

  test("a webhook URL is optional and HTTPS", () => {
    expect(webhookProblem("")).toBeUndefined()
    expect(webhookProblem("https://hooks.example.com/hooks/github-app")).toBeUndefined()
    expect(webhookProblem("http://hooks.example.com")).toBe("invalid")
  })

  test("a project picks from every installation's repositories, by name", () => {
    const repos = repositoriesOf({
      installations: [
        {
          id: 2,
          account: "zeta",
          refreshedAt: "",
          repositories: [{ fullName: "zeta/app", defaultBranch: "main", private: true }],
        },
        {
          id: 1,
          account: "acme",
          refreshedAt: "",
          repositories: [{ fullName: "acme/web", defaultBranch: "trunk", private: false }],
        },
      ],
    })
    expect(repos.map((r) => [r.fullName, r.installationId])).toEqual([
      ["acme/web", 1],
      ["zeta/app", 2],
    ])
  })

  test("a grant keeps namespaces it names that are not projects", () => {
    expect(grantChoices(["shop", "blog"], ["legacy", "shop"])).toEqual(["blog", "legacy", "shop"])
  })
})

const installation = (
  id: number,
  projects: string[],
  everyNamespace = false,
): Schemas.GitHubInstallation => ({
  id,
  missing: false,
  account: `account-${id}`,
  accountType: "Organization",
  repositorySelection: "all",
  settingsUrl: "",
  grants: projects.map((namespace) => ({ namespace, state: "granted" })),
  everyNamespace,
})

const cluster = (over: Partial<Schemas.GitHubApp>): Schemas.GitHubApp => ({
  namespace: "builder-system",
  canChange: { allowed: true },
  webUrl: "https://github.com",
  errors: [],
  app: {
    htmlUrl: "https://github.com/apps/z",
    installUrl: "https://github.com/apps/z/installations/new",
    webhook: false,
  },
  installations: [],
  ...over,
})

describe("connecting GitHub from the Git form", () => {
  test("without an App, someone who may make one makes it; anyone else asks", () => {
    expect(connectStep(cluster({ app: undefined }), "shop")?.step).toBe("create")
    expect(
      connectStep(cluster({ app: undefined, canChange: { allowed: false, denied: true } }), "shop")
        ?.step,
    ).toBe("ask")
    const hidden = cluster({
      app: undefined,
      errors: [{ code: 403, reason: "Forbidden", message: "", details: { kind: "secrets" } }],
    })
    expect(connectStep(hidden, "shop")?.step).toBe("ask")
  })

  test("an App installed nowhere is installed on GitHub first", () => {
    expect(connectStep(cluster({}), "shop")).toEqual({
      step: "install",
      installUrl: "https://github.com/apps/z/installations/new",
    })
  })

  test("the project is granted the installations it lacks, never one open to every project", () => {
    const data = cluster({
      installations: [
        installation(1, ["shop"]),
        installation(2, ["blog"]),
        installation(3, [], true),
      ],
    })
    const step = connectStep(data, "shop")
    expect(step?.step).toBe("grant")
    expect(step?.step === "grant" && step.installations.map((i) => i.id)).toEqual([2])
    expect(withProject(["blog"], "shop")).toEqual(["blog", "shop"])
  })

  test("a list to check, or an old Zeabur Builder, sends the person to the settings", () => {
    const unsaved: Schemas.GitHubInstallation = {
      ...installation(2, []),
      grants: [
        { namespace: "blog", state: "unsaved" },
        { namespace: "docs", state: "recreated" },
      ],
    }
    expect(projectsIn(unsaved, "granted", "unsaved")).toEqual(["blog"])
    expect(connectStep(cluster({ installations: [unsaved] }), "shop")?.step).toBe("settings")
    const step = connectStep(cluster({ installations: [unsaved, installation(3, [])] }), "shop")
    expect(step?.step === "grant" && step.installations.map((i) => i.id)).toEqual([3])
    const old = cluster({
      builderUpdate: { installed: "0.3.10", needed: "0.4.0" },
      installations: [installation(2, ["blog"])],
    })
    expect(connectStep(old, "shop")?.step).toBe("settings")
    expect(connectStep(old, "blog")?.step).toBe("install")
  })

  test("a project made again is granted again", () => {
    const again: Schemas.GitHubInstallation = {
      ...installation(2, []),
      grants: [{ namespace: "shop", state: "recreated" }],
    }
    expect(connectStep(cluster({ installations: [again] }), "shop")?.step).toBe("grant")
  })

  test("only someone who may change the App grants", () => {
    const data = cluster({
      canChange: { allowed: false, denied: true },
      installations: [installation(2, ["blog"])],
    })
    expect(connectStep(data, "shop")?.step).toBe("ask")
  })

  test("installations GitHub did not list are a problem to look at, not an empty list", () => {
    expect(connectStep(cluster({ installations: undefined }), "shop")?.step).toBe("problem")
  })
})

describe("a typed GitHub URL of a granted repository", () => {
  const repos = repositoriesOf({
    installations: [
      {
        id: 7,
        account: "acme",
        refreshedAt: "",
        repositories: [{ fullName: "acme/Web", defaultBranch: "main", private: true }],
      },
    ],
  })

  test("is read through the App, whatever the case of its name", () => {
    expect(grantedRepository(repos, { host: "github.com", path: "acme/web" })?.installationId).toBe(
      7,
    )
  })

  test("on another host or another repository, or an address not read, is not", () => {
    expect(grantedRepository(repos, { host: "gitlab.com", path: "acme/web" })).toBeUndefined()
    expect(grantedRepository(repos, { host: "github.com", path: "acme/api" })).toBeUndefined()
    expect(grantedRepository(repos, undefined)).toBeUndefined()
  })
})

test("a reinstall keeps the freshest snapshot for the picker and pasted URLs", () => {
  const old = {
    id: 8,
    account: "acme",
    refreshedAt: "2026-01-01T00:00:00Z",
    repositories: [{ fullName: "acme/Web", defaultBranch: "old", private: false }],
  }
  const current = {
    ...old,
    id: 2,
    refreshedAt: "2026-01-02T00:00:00Z",
    repositories: [{ fullName: "Acme/web", defaultBranch: "main", private: true }],
  }
  for (const installations of [
    [old, current],
    [current, old],
  ]) {
    const repos = repositoriesOf({ installations })
    expect(repos).toHaveLength(1)
    expect(grantedRepository(repos, { host: "github.com", path: "acme/web" })).toEqual({
      installationId: 2,
      account: "acme",
      ...current.repositories[0],
    })
  }
})

test("a missing installation is never offered for a new grant", () => {
  const missing = { ...installation(42, ["shop"]), missing: true }
  expect(connectStep(cluster({ installations: [missing] }), "blog")?.step).toBe("install")
})
