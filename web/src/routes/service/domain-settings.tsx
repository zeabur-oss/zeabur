import { lazy, Suspense, useState, type ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { GateTip, useGate } from "@/components/gate"
import { Group, GroupRow } from "@/components/group"
import { useDraft } from "@/components/plan/draft"
import type { PlanAsk } from "@/components/plan/planner"
import { ManagedNote } from "@/components/rename"
import { useT } from "@/i18n"
import { certificateNow } from "@/model/cluster-issuers"
import { isGateway, servedByTraefik, withAccess } from "@/model/domains"
import { stagedSettings } from "@/model/draft"
import { ERROR_KEYS, pagesUndo, type PageKey } from "@/model/error-pages"
import type { Service } from "@/model/service"
import { errorTextOf, useAllowed, usePages, useRedirect } from "@/routes/service/domain-reads"
import { UndoButton } from "@/routes/service/domain-row"
import { Button } from "@zeabur-oss/design-system/components/button"

const drawers = {
  certificate: lazy(() => import("@/routes/service/domain-certificate")),
  redirect: lazy(() => import("@/routes/service/domain-access")),
  basicAuth: lazy(() => import("@/routes/service/domain-password")),
  ipAllow: lazy(() => import("@/routes/service/domain-allow")),
  errorPages: lazy(() =>
    import("@/routes/service/domain-pages").then((m) => ({ default: m.ErrorPageDrawer })),
  ),
  maintenance: lazy(() =>
    import("@/routes/service/domain-pages").then((m) => ({ default: m.MaintenanceDrawer })),
  ),
}

const MAINTENANCE_KEYS = ["maintenance"] as const

/** A setting by the change that sets it. */
type Setting = keyof typeof drawers

interface Props {
  project: string
  service: Service
  route: Schemas.Route
  host?: string
  check?: Schemas.DomainCheck
  plan: (ask: PlanAsk) => boolean
}

/** Every setting of a domain with what it is now. An Ingress's rules for any host only have the
 * settings of the whole Ingress. */
export function DomainSettings(props: Props) {
  const { project, service, route, host, plan } = props
  const t = useT()
  const [open, setOpen] = useState<Setting>()
  const Drawer = open && drawers[open]
  const row = { ...props, onOpen: setOpen }
  return (
    <>
      <ManagedNote tool={service.provenance.tool} />
      {host ? (
        <Group id="domain-address" title={t("domainPage.address")}>
          <Certificate {...row} host={host} />
          <Redirect {...row} host={host} />
        </Group>
      ) : null}
      <Group id="domain-access" title={t("domainPage.access")}>
        <Password {...row} />
        <AllowedIps {...row} />
      </Group>
      {host ? (
        <Group id="domain-pages" title={t("domainPage.pages")}>
          <ErrorPage {...row} />
          <Maintenance {...row} host={host} />
        </Group>
      ) : null}
      {Drawer ? (
        <Suspense fallback={null}>
          <Drawer
            project={project}
            service={service}
            route={route}
            host={host}
            plan={plan}
            onClose={() => setOpen(undefined)}
          />
        </Suspense>
      ) : null}
    </>
  )
}

type RowProps = Props & { onOpen: (setting: Setting) => void }

/** Whether Traefik serves the route as an Ingress, whose password and allow list it can set. */
const onTraefik = (route: Schemas.Route) => !isGateway(route) && servedByTraefik(route)

function SettingRow({
  project,
  service,
  route,
  host,
  onOpen,
  setting,
  title,
  value,
  button,
  unsupported = false,
  pages,
}: RowProps & {
  setting: Setting
  title: string
  /** What it is now, or why it can't be set here. */
  value?: ReactNode
  button?: string
  unsupported?: boolean
  /** The pages the setting also edits. */
  pages?: readonly PageKey[]
}) {
  const t = useT()
  const gate = useGate(project, "changeDomains")
  const staged = useStaged(route, host, setting, pages)
  if (staged.changes.length > 0)
    return (
      <GroupRow
        title={title}
        sub={
          <>
            {value}
            <span className="ml-3 text-warn-strong">{t("vars.state.changed")}</span>
          </>
        }
      >
        <UndoButton onUndo={staged.undo} of={title} />
      </GroupRow>
    )
  return (
    <GroupRow title={title} sub={value}>
      {unsupported || service.provenance.tool ? null : (
        <GateTip gate={gate}>
          <Button
            variant="secondary"
            size="sm"
            data-testid={`domain-${setting}`}
            onClick={() => onOpen(setting)}
          >
            {button ?? (
              <>
                {t("common.edit")}
                <span className="sr-only"> {title}</span>
              </>
            )}
          </Button>
        </GateTip>
      )}
    </GroupRow>
  )
}

/** The staged changes of one setting, and taking them back without the edits of another. */
function useStaged(
  route: Schemas.Route,
  host: string | undefined,
  setting: Setting,
  pages?: readonly PageKey[],
) {
  const draft = useDraft()
  const all = draft?.changes ?? []
  const own = stagedSettings(all, route.name, host).filter((change) => change.op === setting)
  const { dropped, left } = pages ? pagesUndo(all, own, pages) : {}
  const changes = dropped ? [...own, dropped] : own
  return {
    changes,
    undo: () => {
      draft?.unstage(changes)
      if (left) draft?.stage({ title: "", changes: [left] })
    },
  }
}

function Certificate(props: RowProps & { host: string }) {
  const { route, host, check } = props
  const t = useT()
  const now = certificateNow(route, host)
  const values = {
    issuer: check?.dns === "missing" ? t("domainPage.cert.afterDns") : t("domainPage.cert.auto"),
    secret: t("domainCert.fromOwn"),
    none: t("domainCert.nowNone"),
  }
  return (
    <SettingRow
      {...props}
      setting="certificate"
      title={t("domainPage.certificate")}
      value={isGateway(route) ? t("domainCert.gateway") : values[now.as]}
      unsupported={isGateway(route)}
    />
  )
}

function Redirect(props: RowProps & { host: string }) {
  const { project, route, host } = props
  const t = useT()
  const readable = withAccess(route) !== undefined
  const redirect = useRedirect(project, readable ? route : undefined, host)
  const words = () => {
    if (!readable) return t("domainPage.onlyTraefik")
    if (!redirect) return t("domainPage.noRedirect")
    if (!redirect.to) return t("domainAccess.redirects")
    return t(redirect.permanent ? "domainPage.movedTo" : "domainPage.sentTo", redirect.to)
  }
  return (
    <SettingRow
      {...props}
      setting="redirect"
      title={t("domainPage.redirect")}
      value={words()}
      unsupported={!readable}
    />
  )
}

function Password(props: RowProps) {
  const { route } = props
  const t = useT()
  const settable = onTraefik(route)
  return (
    <SettingRow
      {...props}
      setting="basicAuth"
      title={t("domainPage.password")}
      value={
        settable
          ? route.basicAuth
            ? t("domainPage.needsPassword")
            : t("domainPage.noPassword")
          : t("domainPage.onlyTraefik")
      }
      unsupported={!settable}
    />
  )
}

function AllowedIps(props: RowProps) {
  const { project, route } = props
  const t = useT()
  const settable = onTraefik(route)
  const allowed = useAllowed(project, settable ? route : undefined)
  const words = () => {
    if (!settable) return t("domainPage.onlyTraefik")
    if (!route.ipAllow) return t("domainPage.everyone")
    return allowed.is === "known" ? t("common.list", allowed.cidrs) : t("domainAccess.allowed")
  }
  return (
    <SettingRow
      {...props}
      setting="ipAllow"
      title={t("domainPage.allowed")}
      value={words()}
      unsupported={!settable}
    />
  )
}

function ErrorPage(props: RowProps) {
  const { project, route } = props
  const t = useT()
  const settable = onTraefik(route)
  const text = errorTextOf(usePages(project))
  const words = () => {
    if (!settable) return t("domainPage.onlyTraefik")
    if (!route.errorPages) return t("domainPage.noErrorPage")
    return text ? t("domainPage.showsError", text.heading) : t("domainPage.showsOwn")
  }
  return (
    <SettingRow
      {...props}
      setting="errorPages"
      title={t("domainPage.errorPage")}
      value={words()}
      unsupported={!settable}
      pages={ERROR_KEYS}
    />
  )
}

function Maintenance(props: RowProps & { host: string }) {
  const t = useT()
  const on = props.route.maintenance?.includes(props.host) ?? false
  return (
    <SettingRow
      {...props}
      setting="maintenance"
      title={t("domainPage.maintenance")}
      value={on ? t("domainPage.seesMaintenance") : t("domainPage.maintenanceFor")}
      button={on ? t("domainPage.endMaintenance") : t("domainPage.startMaintenance")}
      pages={MAINTENANCE_KEYS}
    />
  )
}
