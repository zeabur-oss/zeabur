// What a failed build offers with AI: a Dockerfile where Railpack cannot tell how to build the code,
// and another key or model where the provider refused the one in use.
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
      // The code goes to the provider, and only this says so.
      details: true,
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

const refusals = {
  key: {
    ask: "aiBuilder.refused.ask",
    changed: "aiBuilder.refused.replaced",
    act: "aiBuilder.replaceKey",
  },
  model: {
    ask: "aiBuilder.modelUnknown.ask",
    changed: "aiBuilder.modelUnknown.changed",
    act: "aiBuilder.changeModel",
  },
} as const

/** The provider refused the project's key, or has no such model, in the newest build. */
export function RefusedByProvider({ project, what }: { project: string; what: "key" | "model" }) {
  const t = useT()
  const title = useProjectTitle()(project)
  const { provider, settings, loading } = useProjectAi(project)
  const words = refusals[what]
  const why =
    what === "key"
      ? t("aiBuilder.refused.why", provider, title)
      : t("aiBuilder.modelUnknown.why", provider)
  if (loading) return <Failed why={why} />
  if (!settings) return <Failed why={t("common.sentences", [why, t(words.ask)])} />
  const still = {
    key: settings.projects.some((p) => p.project === project && p.refusedAt),
    model: !!settings.modelUnknownAt,
  }
  // What was saved after this build is not what the provider refused.
  if (!still[what]) return <Failed why={t("common.sentences", [why, t(words.changed)])} />
  return (
    <Failed why={why}>
      <SetUpAi settings={settings} project={project} primary>
        {t(words.act)}
      </SetUpAi>
    </Failed>
  )
}
