import { useEffect } from "react"

import { useT, type Translate } from "@/i18n"
import { usePlace, type Place } from "@/lib/place"

type Parts = (t: Translate, project: string) => string[]

const cluster = (t: Translate, page: string) => [page, t("shell.cluster")]

const own: Partial<Record<Place["route"], Parts>> = {
  "/": (t) => [t("shell.home")],
  "/projects": (t) => [t("shell.projects")],
  "/projects/$project": (_, project) => [project],
  "/projects/$project/objects": (t, project) => [t("project.entry.objects"), project],
  "/projects/$project/create": (t, project) => [t("project.entry.create"), project],
  "/projects/$project/create/$what": (t, project) => [t("project.entry.create"), project],
  "/projects/$project/create/template/$template": (t, project) => [
    t("project.entry.create"),
    project,
  ],
  "/projects/$project/create/yaml": (t, project) => [t("create.title", project)],
  "/projects/$project/settings": (t, project) => [t("project.entry.settings"), project],
  "/projects/$project/settings/members": (t, project) => [t("members.title"), project],
  "/cluster": (t) => [t("shell.cluster")],
  "/cluster/backups": (t) => cluster(t, t("cluster.backups")),
  "/cluster/components": (t) => cluster(t, t("settings.components")),
  "/cluster/events": (t) => cluster(t, t("clusterEvents.title")),
  "/cluster/github-app/continue": (t) => cluster(t, t("cluster.github")),
  "/cluster/security": (t) => cluster(t, t("findings.title")),
  "/cluster/settings": (t) => cluster(t, t("cluster.settings")),
  "/settings": (t) => [t("shell.settings")],
  "/account": (t) => [t("shell.account")],
  "/members": (t) => [t("shell.members")],
  "/members/tokens": (t) => [t("apiTokens.title"), t("shell.members")],
}

/** The words that name the page, most specific first. */
export function titleParts(place: Place, t: Translate): string[] {
  const { project = "" } = place
  const name = place.service ?? place.database ?? place.objectStorage
  if (place.root) return [t("project.entry.objects"), place.root.name, project]
  if (name) return [name.slice(name.lastIndexOf("/") + 1), project]
  if (place.server) return cluster(t, place.server)
  return own[place.route]?.(t, project) ?? []
}

/** Sets the tab's title to where the person is, then Zeabur. */
export function usePageTitle() {
  const t = useT()
  const place = usePlace()
  const title = [...titleParts(place, t), "Zeabur"].join(" – ")
  useEffect(() => {
    document.title = title
  }, [title])
}
