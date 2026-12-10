import type { OpsOf } from "@/components/plan/ops/op"

/** Changes to a running database or object storage, which the server opens when it plans them. */
export const databaseOps: OpsOf<
  | "databaseBackups"
  | "turnOffDatabaseBackups"
  | "backUpDatabaseNow"
  | "removeDatabaseBackup"
  | "reshapeDatabase"
  | "addPerThreadCaches"
  | "createBucket"
  | "deleteBucket"
  | "growObjectStorage"
> = {
  databaseBackups: {
    sentence: (t, c) => t("db.backup.plan", c.name),
    action: (t) => t("db.backup.setUp"),
  },
  turnOffDatabaseBackups: {
    sentence: (t, c) => t("db.backup.planOff", c.name),
    action: (t) => t("db.backup.turnOff"),
  },
  backUpDatabaseNow: {
    sentence: (t, c) => t("db.backup.planNow", c.name),
    action: (t) => t("db.backup.now"),
  },
  removeDatabaseBackup: {
    sentence: (t, c) => t("db.backup.removeTitle", c.backup),
    action: (t) => t("db.backup.remove"),
  },
  reshapeDatabase: {
    sentence: (t, c) => t("db.reshape", c.name),
    action: (t) => t("action.save"),
  },
  addPerThreadCaches: {
    sentence: (t, c) => t("db.rseq.plan", c.name),
    action: (t) => t("db.rseq.fix"),
  },
  createBucket: {
    sentence: (t, c) => t("s3.planBucket", c.bucket, c.store),
    action: (t) => t("action.create"),
  },
  deleteBucket: {
    sentence: (t, c) => t("s3.deleteBucket", c.name),
    action: (t) => t("action.delete"),
  },
  growObjectStorage: {
    sentence: (t, c) => t("s3.grow", c.store),
    action: (t) => t("action.save"),
  },
}
