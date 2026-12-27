import { fixed, type OpsOf } from "@/components/plan/ops/op"

/** The sentence of a Build's change, by its source. */
const SET_BUILD = { git: "confirm.setBuild", upload: "confirm.setBuildUpload" } as const
const CREATE_BUILT = {
  git: "confirm.createBuiltServiceGit",
  upload: "confirm.createBuiltServiceUpload",
} as const

export const buildOps: OpsOf<
  | "rebuild"
  | "uploadToken"
  | "archiveDigest"
  | "buildOptions"
  | "setBuild"
  | "chooseBuild"
  | "removeBuild"
  | "createBuiltService"
  | "compose"
  | "createImageService"
  | "createObjectStorage"
  | "buildLimits"
> = {
  rebuild: {
    sentence: (t, c) => t("confirm.rebuild", c.build),
    action: (t) => t("action.rebuild"),
  },
  uploadToken: {
    sentence: (t, c) => t("confirm.uploadToken", c.build),
    action: (t) => t("action.upload"),
  },
  archiveDigest: {
    sentence: (t, c) => t("confirm.archiveDigest", c.build),
    action: (t) => t("action.upload"),
  },
  buildOptions: {
    sentence: (t, c) => t("confirm.buildOptions", c.build),
    action: (t) => t("action.saveBuildOptions"),
  },
  setBuild: {
    sentence: (t, c) => t(SET_BUILD[c.build.source.type], c.workload.name),
    action: (t) => t("action.connectGit"),
  },
  chooseBuild: {
    sentence: (t, c) => t("confirm.chooseBuild", c.container, c.build),
    action: (t) => t("builds.useSource"),
  },
  removeBuild: {
    sentence: (t, c) => t("confirm.removeBuild", c.workload.name),
    action: (t) => t("action.stopBuilding"),
  },
  createBuiltService: {
    sentence: (t, c) => t(CREATE_BUILT[c.build.source.type], c.name),
    action: (t) => t("action.create"),
  },
  compose: {
    sentence: (t, c) => t("confirm.compose", Object.values(c.published ?? {})),
    action: (t) => t("action.deploy"),
  },
  createObjectStorage: {
    sentence: (t, c) => t("confirm.createObjectStorage", c.name, c.buckets ?? []),
    action: (t) => t("action.create"),
  },
  createImageService: {
    sentence: (t, c) =>
      c.host
        ? t("confirm.createImageServicePublic", c.name, c.host)
        : c.port
          ? t("confirm.createImageServiceInside", c.name)
          : t("confirm.createImageService", c.name),
    action: (t) => t("action.create"),
  },
  buildLimits: fixed("confirm.buildLimits", "action.saveBuildLimits"),
}
