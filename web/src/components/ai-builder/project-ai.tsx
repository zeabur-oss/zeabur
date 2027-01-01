// Whether AI can write Dockerfiles in one project, for the places in a service that offer it.
import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"

import { aiBuilderQuery, projectAiBuilderQuery } from "@/api/ai-builder"
import { buildsQuery } from "@/api/queries/deployments"
import { AiBuilderForm } from "@/components/ai-builder/form"
import { useProjectTitle } from "@/components/members/access"
import { useT } from "@/i18n"
import { providerName, type AiSettings } from "@/model/ai-builder"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"

export interface ProjectAi {
  /** Nothing while it is not known. */
  on: boolean | undefined
  provider: string
  /** Whether the person may change the settings is still being read. */
  loading: boolean
  /** The cluster's settings, when the person may change them. */
  settings?: AiSettings
}

/** Reads nothing while it is not `wanted`. */
export function useProjectAi(project: string, wanted = true): ProjectAi {
  const t = useT()
  const here = useQuery({ ...projectAiBuilderQuery(project), enabled: wanted && !!project }).data
  const builds = useQuery({
    ...buildsQuery(project),
    enabled: wanted && !!project,
    refetchInterval: false,
  })
  const { data: settings, isLoading } = useQuery({
    ...aiBuilderQuery,
    enabled: wanted && here?.canEnable === true,
  })
  const provider = builds.data?.agent?.provider
  return {
    on: here && here.state !== "unknown" ? here.state === "on" : undefined,
    provider: provider ? providerName(provider) : t("aiBuilder.anyProvider"),
    loading: !here || isLoading,
    settings: settings?.canChange && !settings.managedBy ? settings : undefined,
  }
}

/** Opens the cluster's AI settings with this project checked. */
export function SetUpAi({
  settings,
  project,
  primary = false,
  children,
}: {
  settings: AiSettings
  project: string
  primary?: boolean
  children: ReactNode
}) {
  const [open, setOpen] = useState(false)
  return (
    <>
      <Button
        type="button"
        size="sm"
        variant={primary ? "default" : "outline"}
        onClick={() => setOpen(true)}
      >
        {children}
      </Button>
      {open ? (
        <AiBuilderForm settings={settings} project={project} onClose={() => setOpen(false)} />
      ) : null}
    </>
  )
}

/** Why AI can't be used; nothing while that is not known. */
export function useAiOff(project: string, ai: ProjectAi) {
  const t = useT()
  const title = useProjectTitle()(project)
  if (ai.on !== false || ai.loading) return undefined
  return t(ai.settings ? "aiBuilder.offHere" : "aiBuilder.offAsk", title)
}

/** Under the build method when AI is chosen and the project cannot use it. */
export function AiOff({ project, ai }: { project: string; ai: ProjectAi }) {
  const t = useT()
  const off = useAiOff(project, ai)
  if (!off) return null
  return (
    <Card variant="list">
      <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3 type-body">
        <p className="min-w-0 text-secondary">{off}</p>
        {ai.settings ? (
          <SetUpAi settings={ai.settings} project={project}>
            {t("aiBuilder.setUp")}
          </SetUpAi>
        ) : null}
      </div>
    </Card>
  )
}
