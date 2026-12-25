import { fixed, type OpsOf } from "@/components/plan/ops/op"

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
  adopt: fixed("confirm.adopt", "action.adopt"),
  unadopt: fixed("confirm.unadopt", "action.unadopt"),
  createProject: fixed("confirm.createProject", "action.create"),
  deleteProject: fixed("confirm.deleteProject", "action.deleteProject"),
  forceDeleteProject: fixed("confirm.forceDeleteProject", "action.forceDeleteProject"),
  details: fixed("confirm.details", "action.saveDetails"),
  skipSuggestion: fixed("confirm.skipSuggestion", "action.saveDetails"),
  warnRestricted: fixed("confirm.warnRestricted", "action.addLabel"),
}
