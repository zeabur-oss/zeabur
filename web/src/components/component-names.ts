// What a component is for, in the person's language. The catalog gives its product name.
import type { Schemas } from "@/api/client"
import { useT } from "@/i18n"

const databases = [
  "cloudnative-pg",
  "dragonfly-operator",
  "mariadb-operator",
  "moco",
  "percona-mongodb",
] as const

/** The components whose workloads Zeabur finds, so it knows when one is down. */
const checked = [
  "blackbox-exporter",
  "cert-manager",
  "crowdsec",
  "external-secrets",
  "falco",
  "k8up",
  "keda",
  "keda-http-add-on",
  "keel",
  "local-path-provisioner",
  "longhorn",
  "metrics-server",
  "reloader",
  "request-metrics",
  "seaweedfs-operator",
  "system-upgrade-controller",
  "traefik",
  "trivy-operator",
  "velero",
  "vertical-pod-autoscaler",
  "victoria-logs",
  "victoria-metrics-operator",
  "zeabur-builder",
] as const

const titled = [...databases, ...checked, "tailscale-operator", "victoria-metrics"] as const

const among = <Id extends string>(ids: readonly Id[], id: string): id is Id =>
  (ids as readonly string[]).includes(id)

/** What the component does; its product name when the catalog has a component this Zeabur does not
 * know. */
export function useComponentTitle() {
  const t = useT()
  return ({ id, displayName }: Pick<Schemas.Component, "id" | "displayName">) =>
    among(titled, id) ? t(`component.title.${id}`) : displayName
}

/** What does not work while the component is down. */
export function useComponentLoss() {
  const t = useT()
  return (id: string) =>
    among(databases, id)
      ? t("component.down.database")
      : among(checked, id)
        ? t(`component.down.${id}`)
        : undefined
}
