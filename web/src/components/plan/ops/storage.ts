import { plainAmount } from "@/lib/quantity"
import type { Translate } from "@/i18n"
import { type ChangeOf, type OpsOf } from "@/components/plan/ops/op"

const addVolumeSentence = (t: Translate, change: ChangeOf<"addVolume">) =>
  change.container
    ? t(
        "confirm.addVolumeIn",
        plainAmount(t, change.volume.size, "bytes"),
        change.workload.name,
        change.container,
      )
    : t("confirm.addVolume", plainAmount(t, change.volume.size, "bytes"), change.workload.name)

function mountSentence(t: Translate, change: ChangeOf<"editMount">): string {
  const path = change.newMountPath ?? change.mountPath
  const moved =
    change.newMountPath && change.newMountPath !== change.mountPath
      ? t("confirm.moveMount", change.workload.name, change.mountPath, change.newMountPath)
      : undefined
  const mode =
    change.readOnly === true
      ? t("confirm.readOnly", path, change.workload.name)
      : change.readOnly === false
        ? t("confirm.writable", path, change.workload.name)
        : undefined
  return t("common.sentences", [moved, mode]) || t("confirm.mount", change.workload.name)
}

export const storageOps: OpsOf<
  "expandVolume" | "labelVolume" | "addVolume" | "editMount" | "swapClaim" | "removeVolume"
> = {
  expandVolume: {
    sentence: (t) => t("confirm.noShrink"),
    action: (t, c) => t("action.grow", plainAmount(t, c.size, "bytes")),
  },
  labelVolume: {
    sentence: (t, c) => t("confirm.labelVolume", c.claim),
    action: (t) => t("action.save"),
  },
  addVolume: { sentence: addVolumeSentence, action: (t) => t("action.addVolume") },
  editMount: { sentence: mountSentence, action: (t) => t("action.saveMount") },
  swapClaim: {
    sentence: (t, c) => t("confirm.swapClaim", c.workload.name, c.from, c.to),
    action: (t) => t("action.swapClaim"),
  },
  removeVolume: {
    sentence: (t, c) => t("confirm.removeVolume", c.workload.name, c.mountPath),
    action: (t) => t("action.removeVolume"),
  },
}
