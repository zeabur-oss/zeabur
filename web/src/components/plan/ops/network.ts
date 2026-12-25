import type { Translate } from "@/i18n"
import { limitSentence } from "@/model/ip-limits"
import type { ChangeOf, OpsOf } from "@/components/plan/ops/op"

/** What a `publicPort` change does, with the external port when it is another one. */
function publicPortSentence(t: Translate, change: ChangeOf<"publicPort">): string {
  const { name } = "root" in change ? change.root : change.workload
  if (change.remove) return t("confirm.publicPortOff", change.port, name)
  const external = change.external ?? change.port
  if (change.sourceRanges?.length)
    return t("confirm.publicPortLimited", external, name, t("common.list", change.sourceRanges))
  return external === change.port
    ? t("confirm.publicPort", change.port, name)
    : t("confirm.publicPortExternal", change.port, name, external)
}

const limitAction = (t: Translate, change: ChangeOf<"ipAllow" | "egressLimit">) =>
  t(change.enabled ? "action.limitAddresses" : "action.removeLimit")

export const networkOps: OpsOf<
  | "addDomain"
  | "renameDomain"
  | "removeDomain"
  | "redirect"
  | "basicAuth"
  | "ipAllow"
  | "egressLimit"
  | "certificate"
  | "publicPort"
  | "errorPageHtml"
  | "pageServer"
  | "template"
  | "upgradeTemplate"
  | "errorPages"
  | "maintenance"
> = {
  addDomain: {
    sentence: (t, c) => t("confirm.addDomain", c.hostname, c.workload.name),
    action: (t) => t("action.addDomain"),
  },
  renameDomain: {
    sentence: (t, c) => t("confirm.renameDomain", c.from),
    action: (t) => t("action.renameDomain"),
  },
  removeDomain: {
    sentence: (t, c) => t("confirm.removeDomain", c.hostname),
    action: (t) => t("action.removeDomain"),
  },
  redirect: {
    sentence: (t, c) =>
      c.to ? t("confirm.redirect", c.hostname, c.to) : t("confirm.redirectOff", c.hostname),
    action: (t, c) => (c.to ? t("action.redirect") : t("action.stopRedirect")),
  },
  basicAuth: {
    sentence: (t, c) =>
      c.user ? t("confirm.basicAuth", c.route.name) : t("confirm.basicAuthOff", c.route.name),
    action: (t, c) => (c.user ? t("action.askPassword") : t("action.stopPassword")),
  },
  ipAllow: { sentence: limitSentence, action: limitAction },
  egressLimit: { sentence: limitSentence, action: limitAction },
  certificate: {
    sentence: (t, c) =>
      c.certificate.type === "own"
        ? t("confirm.certificateOwn", c.hostname)
        : t("confirm.certificateIssuer", c.hostname, c.certificate.name),
    action: (t) => t("action.useCertificate"),
  },
  publicPort: {
    sentence: publicPortSentence,
    action: (t, c) => (c.remove ? t("action.closePort") : t("action.openPort")),
  },
  errorPageHtml: {
    sentence: (t) => t("confirm.errorPageHtml"),
    action: (t) => t("action.savePages"),
  },
  pageServer: {
    sentence: (t) => t("confirm.pageServer"),
    action: (t) => t("action.create"),
  },
  template: {
    sentence: (t, c) =>
      c.inputs?.name
        ? t("confirm.namedTemplate", c.template, c.inputs.name)
        : t("confirm.template", c.template),
    action: (t) => t("action.deploy"),
  },
  upgradeTemplate: {
    sentence: (t, c) =>
      c.restoreRevision
        ? t("confirm.restoreTemplate", c.template, String(c.restoreRevision))
        : t("confirm.upgradeTemplate", c.template),
    action: (t, c) => (c.restoreRevision ? t("action.restoreTemplate") : t("action.upgrade")),
  },
  errorPages: {
    sentence: (t, c) =>
      c.enabled ? t("confirm.errorPages", c.route.name) : t("confirm.errorPagesOff", c.route.name),
    action: (t, c) => (c.enabled ? t("action.showErrorPages") : t("action.hideErrorPages")),
  },
  maintenance: {
    sentence: (t, c) =>
      c.enabled ? t("confirm.maintenance", c.hostname) : t("confirm.maintenanceOff", c.hostname),
    action: (t, c) => (c.enabled ? t("action.startMaintenance") : t("action.endMaintenance")),
  },
}
