// Opens a terminal where the person has theirs: in the dock when Zeabur runs in a cluster or in a
// browser, in their own terminal app when it runs in Zeabur Desktop.
import { useQuery } from "@tanstack/react-query"
import { toast } from "sonner"

import { toProblem, type Schemas } from "@/api/client"
import { clusterToolsQuery } from "@/api/cluster-tools"
import { sessionQuery } from "@/api/queries/session"
import * as zeabur from "@/api/zeabur"
import { useClusterAdmin } from "@/components/gate"
import { failureOf } from "@/components/plan/failure"
import { useI18n, useT, type Locale, type Translate } from "@/i18n"
import { openDatabaseShell, openServerShell, openShell, openShellIn } from "@/lib/dock"
import { openingKey, openingTerminals, terminalCommand } from "@/lib/terminal-command"
import type { DatabaseSummary } from "@/model/databases"
import { podRuns, type Service } from "@/model/service"
import { toolsLauncher } from "@/model/terminal"

export const useOwnTerminal = () => useQuery(sessionQuery).data?.ownTerminal ?? undefined

/** Whether a terminal in this container's pod or on this server is being opened outside the page. */
export const useOpening = (kind: "container" | "server", name: string) =>
  openingTerminals.useValue().includes(`${kind}/${name}`)

export function useOpenTerminal() {
  const t = useT()
  const { locale } = useI18n()
  const own = useOwnTerminal()
  const outside = (place: string, body: Schemas.OpenTerminal) =>
    void openOutside(t, locale, place, body)
  return {
    service: (
      project: string,
      service: Pick<Service, "kind" | "name" | "pods">,
      pod?: string,
      container?: string,
    ) => {
      if (own !== "app") return openShell(project, service, pod)
      const named = pod ?? (service.pods.find((p) => p.ready) ?? service.pods.find(podRuns))?.name
      if (named) outside(service.name, { op: "container", project, pod: named, container })
      else toast.error(t("logs.noPods"), { description: t("terminal.noPodsBody") })
    },
    /** In a folder of a replica's container. */
    folder: (
      project: string,
      service: Pick<Service, "kind" | "name">,
      place: { pod: string; container: string },
      folder: string,
    ) => {
      if (own !== "app") return openShellIn(project, service, place, folder)
      outside(service.name, { op: "container", project, ...place, folder })
    },
    database: (project: string, database: DatabaseSummary, pod?: string) => {
      if (own !== "app") return openDatabaseShell(project, database, pod)
      const { provider, name } = database
      outside(name, { op: "database", project, provider, name, pod })
    },
    server: (node: string) => (own ? outside(node, { op: "server", node }) : openServerShell(node)),
  }
}

async function openOutside(
  t: Translate,
  locale: Locale,
  place: string,
  body: Schemas.OpenTerminal,
) {
  // It can take some seconds; a second press must not open a second one.
  const key = openingKey(body)
  if (openingTerminals.get().includes(key)) return
  openingTerminals.set([...openingTerminals.get(), key])
  const id = toast.loading(t("ownTerminal.opening", place))
  try {
    const opened = await zeabur.openTerminal(body)
    if (opened.type === "command") {
      toast.dismiss(id)
      terminalCommand.set({ ...opened, place, server: body.op === "server" })
      return
    }
    toast.dismiss(id)
    // Before the next one, which it would cover.
    if (opened.missingApp)
      toast.info(t("ownTerminal.missingApp", opened.missingApp), {
        duration: Infinity,
        closeButton: true,
      })
    const description = [
      opened.limitHours ? t("ownTerminal.limit", opened.limitHours) : undefined,
      opened.debug ? t("ownTerminal.debug") : undefined,
    ].find((note) => note !== undefined)
    if (opened.limitHours) toast.success(t("ownTerminal.openedServer", place), { description })
    else if (description) toast.info(t("ownTerminal.opened", place), { description })
  } catch (error) {
    const { title, description } = failureOf(t, locale, toProblem(error))
    toast.error(title, { id, description, duration: Infinity, closeButton: true })
  } finally {
    openingTerminals.set(openingTerminals.get().filter((k) => k !== key))
  }
}

/** The cluster terminal and commands that run in it require a cluster administrator. */
export function useClusterTools() {
  const admin = useClusterAdmin()
  const local = useOwnTerminal()
  const enabled = admin && !local
  const { data, error, isPending } = useQuery({ ...clusterToolsQuery, enabled })
  const { ready, notice } = toolsLauncher(data, error, admin)
  return {
    pending: enabled && isPending,
    ready: enabled && ready,
    serverReady: admin && (!!local || ready),
    notice: enabled ? notice : undefined,
  }
}
