import { useEffect } from "react"

import { useT, type Translate } from "@/i18n"
import { usePlace, type Place } from "@/lib/place"
import { isKind } from "@/model/problem"

type Parts = (t: Translate, project: string, place: Place) => string[]

const cluster = (t: Translate, page: string) => [page, t("shell.cluster")]

const named: Parts = (_, project, place) => {
  const name = place.service ?? place.database ?? place.objectStorage ?? ""
  return [name.slice(name.lastIndexOf("/") + 1), project]
}

const own: Record<Place["route"], Parts> = {
  __root__: (t) => [t("common.notFound")],
  "/problems/$kind": (t, _, { problem }) => [
    problem && isKind(problem) ? t(`problem.title.${problem}`) : t("common.notFound"),
  ],
  "/projects/$project/services/$kind/$name": named,
  "/projects/$project/databases/$engine/$name": named,
  "/projects/$project/object-storage/$name": named,
  "/projects/$project/changes": (t, project) => [t("project.entry.changes"), project],
  "/projects/$project/suggestions": (t, project) => [t("suggestions.title"), project],
  "/projects/$project/data": (t, project, { dataTab }) => [
    t(dataTab === "backups" ? "backups.title" : "data.disks"),
    t("project.entry.data"),
    project,
  ],
  "/cluster/servers/$server": (t, _, { server }) => cluster(t, server ?? t("cluster.nodes")),
  "/cluster/": (t) => [t("shell.cluster")],
  "/cluster/notifications": (t) => cluster(t, t("cluster.settings")),
  "/cluster/github-app": (t) => cluster(t, t("cluster.settings")),
  "/cluster/disks": (t) => cluster(t, t("data.disks")),
  "/": (t) => [t("shell.home")],
  "/projects": (t) => [t("shell.projects")],
  "/projects/$project": (t, project, place) =>
    place.service ? named(t, project, place) : [project],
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
  "/account": (t) => [t("settings.title")],
  "/members": (t) => [t("shell.members")],
  "/members/tokens": (t) => [t("apiTokens.title"), t("shell.members")],
  "/members/apps": (t) => [t("apps.title"), t("shell.members")],
}

/** The words that name the page, most specific first. */
export function titleParts(place: Place, t: Translate): string[] {
  const { project = "" } = place
  if (place.root) return [t("project.entry.objects"), place.root.name, project]
  return own[place.route](t, project, place)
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
