import type { Translate } from "@/i18n"
import type { ChangeOf, OpsOf } from "@/components/plan/ops/op"

/** An edit of a task reads as Pause or Resume when that is all it does. */
function editTaskWords(t: Translate, change: ChangeOf<"editTask">) {
  const pauseOnly =
    typeof change.paused === "boolean" &&
    Object.entries(change).every(([k, v]) => ["op", "cronJob", "paused"].includes(k) || v == null)
  if (!pauseOnly)
    return { sentence: t("confirm.editTask", change.cronJob), action: t("action.saveSchedule") }
  return change.paused
    ? { sentence: t("confirm.pauseTask", change.cronJob), action: t("action.pause") }
    : { sentence: t("confirm.resumeTask", change.cronJob), action: t("action.resume") }
}

export const taskOps: OpsOf<"scheduleTask" | "runTask" | "editTask"> = {
  scheduleTask: {
    sentence: (t, c) => t("confirm.scheduleTask", c.name, c.from.name),
    action: (t) => t("action.create"),
  },
  runTask: {
    sentence: (t, c) => t("confirm.runTask", c.cronJob),
    action: (t) => t("tasks.runNow"),
  },
  editTask: {
    sentence: (t, c) => editTaskWords(t, c).sentence,
    action: (t, c) => editTaskWords(t, c).action,
  },
}
