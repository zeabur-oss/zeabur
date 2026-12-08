// An edge's evidence in words: "Both read the secret db-credentials, named in the variable API_URL".
import type { Translate } from "@/i18n"
import type { Edge, Evidence } from "@/model/connections"

function evidenceText(evidence: Evidence, t: Translate): string {
  switch (evidence.type) {
    case "route":
      return t("edge.route")
    case "sharedObject":
      return evidence.object.kind === "Secret"
        ? t("edge.sharedSecret", evidence.object.name)
        : evidence.object.kind === "ConfigMap"
          ? t("edge.sharedConfig", evidence.object.name)
          : t("edge.shared", evidence.object.kind, evidence.object.name)
    case "envValue":
      return t("edge.env", evidence.variable)
  }
}

// Evidence differs by container, which the words leave out, so the same words show once.
export const edgeText = (edge: Edge, t: Translate) =>
  t("edge.reasons", [...new Set(edge.evidence.map((e) => evidenceText(e, t)))])
