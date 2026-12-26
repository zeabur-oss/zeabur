import { lazy, Suspense, useState, type ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { GateTip, useGate } from "@/components/gate"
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
import { Card, CardRow } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"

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

type ChangeOf<S extends Setting> = Extract<Schemas.Change, { op: S }>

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
        <Section id="domain-address" title={t("domainPage.address")}>
          <Card>
            <Certificate {...row} host={host} />
            <Redirect {...row} host={host} />
          </Card>
        </Section>
      ) : null}
      <Section id="domain-access" title={t("domainPage.access")}>
        <Card>
          <Password {...row} />
          <AllowedIps {...row} />
        </Card>
      </Section>
      {host ? (
        <Section id="domain-pages" title={t("domainPage.pages")}>
          <Card>
            <ErrorPage {...row} />
            <Maintenance {...row} host={host} />
          </Card>
        </Section>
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

function SettingRow<S extends Setting>({
  project,
  service,
  route,
  host,
  onOpen,
  setting,
  title,
  value,
  next,
  button,
  unsupported = false,
  pages,
}: RowProps & {
  setting: S
  title: string
  /** What it is now, or why it can't be set here. */
  value?: ReactNode
  /** What it becomes once the staged change applies. */
  next: (change: ChangeOf<S>) => string
  button?: string
  unsupported?: boolean
  /** The pages the setting also edits. */
  pages?: readonly PageKey[]
}) {
  const gate = useGate(project, "changeDomains")
  const staged = useStaged(route, host, setting, pages)
  const [change] = staged.own
  if (staged.changes.length > 0)
    return <ChangedRow title={title} next={change && next(change)} onUndo={staged.undo} />
  return (
    <CardRow label={title} description={value}>
      {unsupported || service.provenance.tool ? null : (
        <GateTip gate={gate}>
          <Button
            variant="secondary"
            data-testid={`domain-${setting}`}
            onClick={() => onOpen(setting)}
          >
            {button ?? <EditWord of={title} />}
          </Button>
        </GateTip>
      )}
    </CardRow>
  )
}

function EditWord({ of }: { of: string }) {
  const t = useT()
  return (
    <>
      {t("common.edit")}
      <span className="sr-only"> {of}</span>
    </>
  )
}

function ChangedRow({ title, next, onUndo }: { title: string; next?: string; onUndo: () => void }) {
  const t = useT()
  return (
    <CardRow
      label={title}
      description={
        <span className="flex flex-wrap gap-x-3">
          {next ? <span>{next}</span> : null}
          <span className="text-warn-strong">{t("vars.state.changed")}</span>
        </span>
      }
    >
      <UndoButton onUndo={onUndo} of={title} />
    </CardRow>
  )
}

/** The staged changes of one setting, and taking them back without the edits of another. */
function useStaged<S extends Setting>(
  route: Schemas.Route,
  host: string | undefined,
  setting: S,
  pages?: readonly PageKey[],
) {
  const draft = useDraft()
  const all = draft?.changes ?? []
  const own = stagedSettings(all, route.name, host).filter(
    (change): change is ChangeOf<S> => change.op === setting,
  )
  const { dropped, left } = pages ? pagesUndo(all, own, pages) : {}
  const changes = dropped ? [...own, dropped] : own
  return {
    own,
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
      next={({ certificate }) => (certificate.type === "own" ? values.secret : values.issuer)}
      unsupported={isGateway(route)}
    />
  )
}

function Redirect(props: RowProps & { host: string }) {
  const { project, route, host } = props
  const t = useT()
  const readable = withAccess(route) !== undefined
  const redirect = useRedirect(project, readable ? route : undefined, host)
  const sends = (to: string, permanent?: boolean) =>
    t(permanent ? "domainPage.movedTo" : "domainPage.sentTo", to)
  const words = () => {
    if (!readable) return t("domainPage.onlyTraefik")
    if (!redirect) return t("domainPage.noRedirect")
    return redirect.to ? sends(redirect.to, redirect.permanent) : t("domainAccess.redirects")
  }
  return (
    <SettingRow
      {...props}
      setting="redirect"
      title={t("domainPage.redirect")}
      value={words()}
      next={({ to, permanent }) => (to ? sends(to, permanent) : t("domainPage.noRedirect"))}
      unsupported={!readable}
    />
  )
}

function Password(props: RowProps) {
  const { route } = props
  const t = useT()
  const settable = onTraefik(route)
  const words = (on: boolean) => t(on ? "domainPage.needsPassword" : "domainPage.noPassword")
  return (
    <SettingRow
      {...props}
      setting="basicAuth"
      title={t("domainPage.password")}
      value={settable ? words(route.basicAuth != null) : t("domainPage.onlyTraefik")}
      next={({ user }) => words(user != null)}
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
      next={({ enabled, cidrs = [] }) =>
        enabled ? t("common.list", cidrs) : t("domainPage.everyone")
      }
      unsupported={!settable}
    />
  )
}

function ErrorPage(props: RowProps) {
  const { project, route } = props
  const t = useT()
  const settable = onTraefik(route)
  const text = errorTextOf(usePages(project))
  const words = (on: boolean) => {
    if (!on) return t("domainPage.noErrorPage")
    return text ? t("domainPage.showsError", text.heading) : t("domainPage.showsOwn")
  }
  return (
    <SettingRow
      {...props}
      setting="errorPages"
      title={t("domainPage.errorPage")}
      value={settable ? words(route.errorPages != null) : t("domainPage.onlyTraefik")}
      next={({ enabled }) => words(enabled)}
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
      next={({ enabled }) => t(enabled ? "domainPage.toMaintenance" : "domainPage.toSite")}
      button={on ? t("domainPage.endMaintenance") : t("domainPage.startMaintenance")}
      pages={MAINTENANCE_KEYS}
    />
  )
}
