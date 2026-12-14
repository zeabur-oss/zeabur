import { rules } from "@/api/rules"

/** The fields from an object of a built-in kind down to its pod template, as the server lists
 * them; `undefined` for a kind with none. */
export const podTemplatePath = (
  apiVersion: unknown,
  kind: unknown,
): readonly string[] | undefined =>
  rules.PodTemplates.default.find((at) => at.apiVersion === apiVersion && at.kind === kind)?.path
