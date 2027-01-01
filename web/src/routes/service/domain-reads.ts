// What a domain's settings are now. The drawers that change them load on their own.
import { useQuery } from "@tanstack/react-query"

import { unreadWhy, isUnread, type Schemas, shownData } from "@/api/client"
import { configMapsQuery, objectQuery } from "@/api/queries/objects"
import { projectQuery } from "@/api/queries/projects"
import { useDraft } from "@/components/plan/draft"
import { useT, type Translate } from "@/i18n"
import { useProjectSummary } from "@/lib/project-name"
import { middlewareAddress } from "@/model/domains"
import {
  defaultPage,
  ERROR_KEYS,
  pagesOf,
  sharedText,
  withStaged,
  type Pages,
  type PageText,
} from "@/model/error-pages"
import { sourceRangeOf, type Allowed } from "@/model/ip-limits"
import { projectTitle } from "@/model/project"

/** The target of the `redirectRegex` Zeabur wrote, `replacement: https://<host>/${2}`, read from
 * the Middleware's YAML. */
function redirectOf(yaml: string | undefined): { to: string; permanent: boolean } | undefined {
  const to = /replacement:\s*["']?https:\/\/([^/"'\s]+)\//.exec(yaml ?? "")?.[1]
  return to ? { to, permanent: /permanent:\s*true/.test(yaml ?? "") } : undefined
}

/** The redirect Zeabur wrote for `host`, with its target once the Middleware loads, or the error
 * that kept it from loading. */
export function useRedirect(project: string, route: Schemas.Route | undefined, host?: string) {
  const redirect = route?.redirects?.find((r) => r.host === host)
  const said = filterRedirect(redirect)
  const current = useQuery({
    ...objectQuery(project, middlewareAddress(redirect?.middleware ?? "")),
    enabled: redirect !== undefined && !said,
  })
  if (!redirect) return undefined
  if (said) return { ...said, error: undefined }
  return { ...redirectOf(shownData(current)?.yaml), error: unreadWhy(current) ?? undefined }
}

/** An HTTPRoute's redirect is a filter of the route, which the document already has. */
function filterRedirect(redirect: Schemas.RouteMiddleware | undefined) {
  if (!redirect?.to) return undefined
  return { to: redirect.to, permanent: redirect.permanent ?? true }
}

/** The addresses an Ingress lets through, from its Middleware. */
export function useAllowed(project: string, route: Schemas.Route | undefined): Allowed {
  const middleware = route?.ipAllow?.middleware
  const current = useQuery({
    ...objectQuery(project, middlewareAddress(middleware ?? "")),
    enabled: middleware !== undefined,
  })
  if (!middleware) return { is: "known", cidrs: [] }
  if (isUnread(current)) return { is: "unknown", error: current.error }
  return current.data ? { is: "known", cidrs: sourceRangeOf(current.data.yaml) } : { is: "loading" }
}

/** A page of Zeabur's own look with this title and text. */
export const pageWith = (t: Translate, project: string, { heading, line }: PageText) =>
  defaultPage(t("domainPages.default.lang"), project, heading, line)

function defaults(t: Translate, project: string): Pages {
  const error = pageWith(t, project, {
    heading: t("domainPages.default.error"),
    line: t("domainPages.default.retry"),
  })
  return {
    maintenance: pageWith(t, project, {
      heading: t("domainPages.default.maintenance"),
      line: t("domainPages.default.later"),
    }),
    badGateway: error,
    serviceUnavailable: error,
    gatewayTimeout: error,
  }
}

/** The project's page server and its pages, or the defaults before it exists. */
export function usePages(project: string) {
  const t = useT()
  const title = projectTitle(useProjectSummary(project), project)
  const view = useQuery(projectQuery(project))
  const query = useQuery(configMapsQuery(project))
  const server = view.data?.pageServer ?? undefined
  const found = query.data?.items.find((c) => c.origin.name === server?.pages)
  const staged = useDraft()?.changes ?? []
  const stored = pagesOf(found?.data)
  return {
    ready: view.isSuccess && query.isSuccess,
    server: server !== undefined,
    stored: stored && withStaged(stored, staged),
    title,
    defaults: withStaged(defaults(t, title), staged),
  }
}

/** What the error page says to visitors, for the row that opens it. */
export const errorTextOf = (current: ReturnType<typeof usePages>) =>
  sharedText(ERROR_KEYS.map((key) => (current.stored ?? current.defaults)[key]))
