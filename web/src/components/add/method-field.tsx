import { AiOff, useAiOff, useProjectAi } from "@/components/ai-builder/project-ai"
import { FormField } from "@/components/form-field"
import { useT } from "@/i18n"
import { buildMethods, type BuildMethod } from "@/model/git-service"
import { Select } from "@zeabur-oss/design-system/components/select"

/** AI is chosen in a project that cannot use it: a build would only fail. */
export function useAiMissing(project: string, method: BuildMethod) {
  const byAi = method === "agent"
  const ai = useProjectAi(project, byAi)
  const off = useAiOff(project, ai)
  return { blocked: byAi && ai.on === false, reason: byAi ? off : undefined }
}

/** How the source is built. `auto` offers to choose by the files; `chosen` while it does. */
export function MethodField({
  project,
  value,
  auto,
  source = "add",
  onChange,
}: {
  project: string
  value: BuildMethod
  auto?: { chosen: boolean; dockerfile: boolean }
  /** `upload` says "folder" where `add` says "repository". */
  source?: "add" | "upload"
  onChange: (method: BuildMethod | "auto") => void
}) {
  const t = useT()
  const byAi = value === "agent" && !auto?.chosen
  const ai = useProjectAi(project, byAi)
  const offered = auto ? (["auto", ...buildMethods] as const) : buildMethods
  const hint = auto?.chosen
    ? t(auto.dockerfile ? "add.methodHint.found" : "add.methodHint.auto")
    : t(`${source}.methodHint.${value}`)
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <FormField
        label={t("add.field.method")}
        hint={
          byAi && ai.on === false
            ? undefined
            : t("common.sentences", [hint, byAi ? t("aiBuilder.sends", ai.provider) : undefined])
        }
      >
        <Select
          size="sm"
          className="w-full"
          value={auto?.chosen ? "auto" : value}
          onValueChange={(next) => onChange(next as BuildMethod | "auto")}
          items={offered.map((m) => ({ value: m, label: t(`add.method.${m}`) }))}
        />
      </FormField>
      {byAi ? <AiOff project={project} ai={ai} /> : null}
    </div>
  )
}
