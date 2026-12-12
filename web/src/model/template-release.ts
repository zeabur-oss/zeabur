import type { Translate } from "@/i18n"
import type { DeployedTemplate } from "@/api/zeabur"
import type { Change } from "@/api/zeabur"

export function releaseChanges(
  changes: Change[],
  edits: Record<string, string>,
  record: boolean,
  revision?: number | null,
): Change[] {
  return changes.map((change) => {
    if (change.op === "template")
      return {
        ...change,
        ...(Object.keys(edits).length ? { edits } : {}),
        ...(record ? { recordRelease: true } : {}),
      }
    if (change.op === "upgradeTemplate" && revision) return { ...change, releaseRevision: revision }
    return change
  })
}

export function restorePlan(
  t: Translate,
  installed: DeployedTemplate,
  revision: string,
  restore: number,
) {
  return {
    title: t("add.restoreTitle", String(restore)),
    notes: [t("add.restoreNote")],
    changes: [
      {
        op: "upgradeTemplate" as const,
        template: installed.template,
        revision,
        domain: installed.domain,
        inputs: installed.inputs,
        releaseRevision: installed.releaseRevision,
        restoreRevision: restore,
      },
    ],
  }
}
