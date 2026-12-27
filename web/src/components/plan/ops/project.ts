import { fixed, type OpsOf } from "@/components/plan/ops/op"
import { changesBuilds } from "@/model/project"

export const projectOps: OpsOf<
  | "adopt"
  | "unadopt"
  | "createProject"
  | "deleteProject"
  | "forceDeleteProject"
  | "details"
  | "skipSuggestion"
  | "warnRestricted"
> = {
  adopt: {
    sentence: (t, _, plan) => t(changesBuilds(plan) ? "confirm.adoptWithBuilds" : "confirm.adopt"),
    action: (t) => t("action.adopt"),
  },
  unadopt: {
    sentence: (t, _, plan) =>
      t(changesBuilds(plan) ? "confirm.unadoptWithBuilds" : "confirm.unadopt"),
    action: (t) => t("action.unadopt"),
  },
  createProject: {
    sentence: (t, _, plan) =>
      changesBuilds(plan)
        ? t("common.sentences", [t("confirm.createProject"), t("confirm.allowBuilds")])
        : t("confirm.createProject"),
    action: (t) => t("action.create"),
  },
  deleteProject: fixed("confirm.deleteProject", "action.deleteProject"),
  forceDeleteProject: fixed("confirm.forceDeleteProject", "action.forceDeleteProject"),
  details: fixed("confirm.details", "action.saveDetails"),
  skipSuggestion: fixed("confirm.skipSuggestion", "action.saveDetails"),
  warnRestricted: fixed("confirm.warnRestricted", "action.addLabel"),
}
