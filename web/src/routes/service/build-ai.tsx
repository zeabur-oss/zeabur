// What a failed build offers with AI: a Dockerfile where Railpack cannot tell how to build the code,
// and another key where the provider refused the project's.
import type { ReactNode } from "react"

import { SetUpAi, useProjectAi } from "@/components/ai-builder/project-ai"
import { GateTip, useHereGate } from "@/components/gate"
import { useProjectTitle } from "@/components/members/access"
import { usePlanner } from "@/components/plan/planner"
import { useT } from "@/i18n"
import { Button } from "@zeabur-oss/design-system/components/button"

function Failed({ why, children }: { why: string; children?: ReactNode }) {
  return (
    <div className="flex flex-col items-start gap-3">
      <p className="text-sm text-fail-strong">{why}</p>
      {children}
    </div>
  )
}

/** Railpack could not plan the newest build. Nothing goes to the provider before the person confirms. */
export function LetAiWrite({ project, build }: { project: string; build: string }) {
  const t = useT()
  const title = useProjectTitle()(project)
  const gate = useHereGate("build")
  const ai = useProjectAi(project)
  const { plan, dialog } = usePlanner(project, undefined, true)
  if (ai.on === undefined || ai.loading) return <Failed why={t("builds.reason.PlanFailed")} />
  if (!ai.on && !ai.settings) return <Failed why={t("aiBuilder.planFailed.ask", title)} />
  if (!ai.on && ai.settings)
    return (
      <Failed why={t("aiBuilder.planFailed.setUp", title)}>
        <SetUpAi settings={ai.settings} project={project} primary>
          {t("aiBuilder.setUp")}
        </SetUpAi>
      </Failed>
    )
  const ask = () =>
    plan({
      title: t("aiBuilder.write.title", build),
      changes: [
        { op: "buildOptions", build, method: "agent" },
        { op: "rebuild", build },
      ],
      summary: {
        lines: [t("aiBuilder.write.reads", ai.provider, build), t("aiBuilder.write.once")],
        action: t("aiBuilder.write.action"),
      },
    })
  return (
    <Failed why={t("aiBuilder.planFailed.on")}>
      <GateTip gate={gate}>
        <Button size="sm" onClick={ask}>
          {t("add.method.agent")}
        </Button>
      </GateTip>
      {dialog}
    </Failed>
  )
}

/** The provider refused the project's key in the newest build. */
export function KeyRefused({ project }: { project: string }) {
  const t = useT()
  const title = useProjectTitle()(project)
  const { provider, settings, loading } = useProjectAi(project)
  const why = t("aiBuilder.refused.why", provider, title)
  if (loading) return <Failed why={why} />
  if (!settings) return <Failed why={t("common.sentences", [why, t("aiBuilder.refused.ask")])} />
  // A key saved after this build is not the one refused.
  if (!settings.projects.some((p) => p.project === project && p.refusedAt))
    return <Failed why={t("common.sentences", [why, t("aiBuilder.refused.replaced")])} />
  return (
    <Failed why={why}>
      <SetUpAi settings={settings} project={project} primary>
        {t("aiBuilder.replaceKey")}
      </SetUpAi>
    </Failed>
  )
}
