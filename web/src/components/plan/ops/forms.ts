import type { OpsOf } from "@/components/plan/ops/op"

/** Forms the server opens into changes when it plans them. */
export const formOps: OpsOf<
  | "isolateProject"
  | "allowNamespace"
  | "disallowNamespace"
  | "privateAddress"
  | "buildOptionsForm"
  | "backUpVolume"
  | "stopVolumeBackups"
  | "backUpVolumeNow"
  | "restoreVolume"
> = {
  isolateProject: {
    sentence: (t) => t("confirm.isolateProject"),
    action: (t) => t("action.isolate"),
  },
  allowNamespace: {
    sentence: (t, c) => t("confirm.allowNamespace", c.from),
    action: (t) => t("action.allow"),
  },
  disallowNamespace: {
    sentence: (t, c) => t("confirm.delete", c.policy),
    action: (t) => t("action.delete"),
  },
  privateAddress: {
    sentence: (t, c) => t("confirm.privateAddress", c.workload.name, c.port),
    action: (t) => t("action.create"),
  },
  buildOptionsForm: {
    sentence: (t, c) => t("confirm.buildOptions", c.build),
    action: (t) => t("action.saveBuildOptions"),
  },
  backUpVolume: {
    sentence: (t, c) => t("confirm.backUpVolume", c.claim),
    action: (t) => t("backups.volume.set"),
  },
  stopVolumeBackups: {
    sentence: (t, c) => t("backups.volume.stopSaid", c.claim, `${c.claim}-backup`),
    action: (t) => t("backups.volume.stop"),
  },
  backUpVolumeNow: {
    sentence: (t, c) => t("confirm.backUpVolumeNow", c.claim),
    action: (t) => t("db.backup.now"),
  },
  restoreVolume: {
    sentence: (t, c) => t("confirm.restoreVolume", c.claim),
    action: (t) => t("action.restore"),
  },
}
