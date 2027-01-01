import { queryOptions } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"

/** The templates deployed in a project, with what each install was given. */
export const deployedTemplatesQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "objects", "templates"],
    queryFn: async ({ signal }) => await zeabur.getDeployedTemplates(project, { signal }),
  })

/** The templates of Zeabur Catalog that Zeabur offers, with whether the cluster serves the
 * components each one needs. */
export const templatesQuery = queryOptions({
  queryKey: ["cluster", "templates"],
  queryFn: async ({ signal }) => await zeabur.listTemplates({ signal }),
})

export const templateReadmeQuery = (template: string, language: zeabur.ReadmeLanguage) =>
  queryOptions({
    queryKey: ["cluster", "templates", template, "readme", language],
    queryFn: async ({ signal }) =>
      await zeabur.getTemplateReadme(template, { language }, { signal }),
    staleTime: Infinity,
  })

/** A repository address as Zeabur Builder reads it; `422` for one it does not take. */
export const gitRepositoryQuery = (url: string) =>
  queryOptions({
    queryKey: ["git-repository", url],
    queryFn: async ({ signal }) => await zeabur.inspectGitRepository({ url }, { signal }),
    staleTime: Infinity,
  })

/** What an image declares (its ports, its user), read from its registry; `unreadable` says why
 * not. A `POST`, since it may carry registry credentials.
 * `turn` tells requests apart in the key, which the cache keeps, so the login stays out of it. */
export const imageInspectionQuery = (project: string, body: Schemas.InspectRequest, turn: number) =>
  queryOptions({
    queryKey: ["project", project, "image", body.image, turn],
    queryFn: async ({ signal }) => await zeabur.inspectImage(project, body, { signal }),
    staleTime: 5 * 60_000,
    gcTime: 0,
    retry: false,
  })

/** The image's own command, read with the first of the pull secrets, or none, that opens it; `null`
 * when none does. */
export const imageCommandQuery = (project: string, image: string, secrets: readonly string[]) =>
  queryOptions({
    queryKey: ["project", project, "image-command", image, secrets],
    queryFn: async ({ signal }) => {
      const pulls = secrets.map((name) => ({ type: "secret" as const, name }))
      for (const pull of [...pulls, undefined]) {
        const read = await zeabur.inspectImage(project, { image, pull }, { signal })
        if (!read.unreadable) return { entrypoint: read.entrypoint, cmd: read.cmd }
      }
      return null
    },
    staleTime: 5 * 60_000,
    retry: false,
  })

/** A Compose file as the services it describes. Kept only while its form is open, as the files may
 * hold passwords. */
export const composeConversionQuery = (project: string, body: Schemas.ComposeRequest) =>
  queryOptions({
    queryKey: ["compose", project, body],
    queryFn: async ({ signal }) => await zeabur.convertCompose(project, body, { signal }),
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
  })

/** Whether a public repository's folder has a `Dockerfile` and the ports it declares; no
 * `dockerfile` in the answer when the server could not look. A `POST`, since an address may hold a
 * token. */
export const sourceInspectionQuery = (project: string, body: Schemas.InspectSourceRequest) =>
  queryOptions({
    queryKey: ["project", project, "git-source", body],
    queryFn: async ({ signal }) => await zeabur.inspectGitSource(project, body, { signal }),
    staleTime: 5 * 60_000,
    retry: false,
  })
