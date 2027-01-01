// The bar of a service: where it is reached, and the one button for what comes next.
import { useQuery } from "@tanstack/react-query"
import { useRef, type ReactNode, type Ref } from "react"
import { toast } from "sonner"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import ArrowUpRightIcon from "~icons/ph/arrow-up-right"
import CopyIcon from "~icons/ph/copy"
import DotsThreeIcon from "~icons/ph/dots-three"
import StackIcon from "~icons/ph/stack"
import TrashIcon from "~icons/ph/trash"

import type { Schemas } from "@/api/client"
import { taskRunsQuery } from "@/api/queries/deployments"
import { ActButton, ActItem, allowed, type Act } from "@/components/act"
import { diagnosisCopy } from "@/components/diagnoses"
import { RefreshItem } from "@/components/freshness"
import { useGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { refusedAmong } from "@/components/refused"
import { RenameItem, type NameEdit } from "@/components/rename"
import { Schedule } from "@/components/schedule"
import { useI18n, useT } from "@/i18n"
import { copyText } from "@/lib/copy"
import { formatDayTime } from "@/lib/format"
import { workloadRef } from "@/lib/objects"
import { cn } from "@/lib/utils"
import {
  hostUrl,
  needsAttention,
  restartsOf,
  sitesOf,
  statusOf,
  type Network,
  type Service,
} from "@/model/service"
import { refusedPlaces } from "@/model/refused-places"
import type { ServicePlace } from "@/lib/page-places"
import { ReplicasMenu, useReplicasList } from "@/routes/service/replicas-menu"
import { useGoBack } from "@/routes/service/standing"
import { Since } from "@/components/since"
import { useNewVersion, useRollBack } from "@/routes/service/status-card"
import { useTaskActions, zoned } from "@/routes/service/task-runs"
import { BarAddress, BarAside, BarButton, PhoneItems } from "@/components/store/bar"
import { YamlItem } from "@/components/store/shell"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import {
  Menu,
  MenuContent,
  MenuItem,
  MenuSeparator,
  MenuTrigger,
} from "@zeabur-oss/design-system/components/menu"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

interface Shown {
  project: string
  service: Service
  network: Network
  onTab: (place: ServicePlace) => void
}

/** The address a browser can open. */
const siteUrl = (network: Network, service: Service) => {
  const [first] = sitesOf(network, service)
  return first && !first.host.includes("*") ? hostUrl(first) : undefined
}

/** How often a failing service restarted, when a schedule runs next, else since when it runs. */
export function ServiceSince({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const restarts = restartsOf(service)
  if (service.schedule) return <NextRun project={project} service={service} />
  if (needsAttention(statusOf(service)) && restarts > 0) return t("overview.restarted", restarts)
  return <Since of={service} />
}

function NextRun({ project, service }: { project: string; service: Service }) {
  const { t, locale } = useI18n()
  const { nextAt } = useQuery(taskRunsQuery(project, service.name)).data ?? {}
  return nextAt ? t("tasks.nextAt", formatDayTime(nextAt, locale)) : null
}

export function ServiceAddress({
  service,
  network,
  unreadable,
  onTab,
}: Omit<Shown, "project"> & { unreadable: Schemas.Status[] }) {
  const t = useT()
  const [first, ...more] = sitesOf(network, service)
  if (service.schedule)
    return (
      <span className="min-w-0 truncate">
        <Schedule cron={zoned(service.schedule.cron, service.schedule.timeZone)} />
      </span>
    )
  if (!first) {
    const unread = refusedAmong(unreadable, refusedPlaces.routes).length > 0
    return (
      <span className="min-w-0 truncate text-secondary">
        {t(unread ? "overview.domainsFailed" : "service.noDomain")}
      </span>
    )
  }
  return (
    <>
      <BarAddress
        text={first.host}
        copy={hostUrl(first)}
        href={first.host.includes("*") ? undefined : hostUrl(first)}
      />
      {more.length > 0 ? (
        <BarAside>
          <button
            type="button"
            className="rounded-sm hover:text-main hover:underline"
            onClick={() => onTab("networking")}
          >
            {t("services.moreDomains", more.length)}
          </button>
        </BarAside>
      ) : null}
    </>
  )
}

/** The room of a button that is not there. */
function Room({
  icon: RoomIcon,
  label,
  className,
}: Pick<Act, "icon" | "label"> & { className?: string }) {
  return (
    <span aria-hidden="true" className={cn("invisible h-0 overflow-hidden", className)}>
      <span className={buttonVariants()}>
        {RoomIcon ? <RoomIcon /> : null}
        {label}
      </span>
    </span>
  )
}

function OpenSite({ url, failing }: { url: string; failing: boolean }) {
  const t = useT()
  return (
    <a
      href={url}
      target="_blank"
      rel="noreferrer noopener"
      className={buttonVariants({ variant: failing ? "secondary" : "default" })}
    >
      <ArrowUpRightIcon aria-hidden="true" />
      {t("service.open")}
      <span className="sr-only"> {t("common.newTab")}</span>
    </a>
  )
}

/** Going back while that is known to help, else opening the website. Both have the same width, and
 * neither shows until it is known which: the other buttons stay in place. */
function SiteButton({
  url,
  back,
  pending,
  failing,
}: {
  url?: string
  back?: Act
  pending: boolean
  /** The website is then not what comes next. */
  failing: boolean
}) {
  const t = useT()
  if (!back && !pending)
    return url ? (
      <span className="hidden @lg/bar:block">
        <OpenSite url={url} failing={failing} />
      </span>
    ) : null
  return (
    <span className="grid">
      {back ? (
        <ActButton act={back} className="w-full" />
      ) : (
        <Room label={t("rollout.rollBackButton")} />
      )}
      {url ? (
        <Room icon={ArrowUpRightIcon} label={t("service.open")} className="hidden @lg/bar:block" />
      ) : null}
    </span>
  )
}

/** Replacing its replicas; a job has none to replace. */
function useRestart(project: string, service: Service) {
  const t = useT()
  const gate = useGate(project, "changeServices")
  const { plan, dialog } = usePlanner(project)
  const { kind, name } = service
  if (kind !== "Deployment" && kind !== "StatefulSet" && kind !== "DaemonSet")
    return { act: undefined, dialog: null }
  const act: Act = {
    label: t("ops.restart"),
    icon: ArrowClockwiseIcon,
    gate,
    run: () =>
      void plan({
        title: t("title.restart", name),
        changes: [{ op: "restart", workload: { kind, name } }],
      }),
  }
  return { act, dialog }
}

interface MenuProps {
  updatedAt: number
  edit: NameEdit
  onDelete: () => void
}

export function ServiceButtons({ updatedAt, edit, onDelete, ...shown }: Shown & MenuProps) {
  const { project, service, network, onTab } = shown
  const url = siteUrl(network, service)
  const goBack = useGoBack(project, service)
  const change = useGate(project, "changeServices")
  const { act, dialog } = useRollBack(project, service, goBack.plan)
  const back = allowed(act)
  const pending = goBack.pending && change.open
  // The count of replicas has no room on a phone beside Roll back.
  const crowded = back !== undefined || pending
  const task = useTaskActions(project, service)
  const restart = useRestart(project, service)
  const second = allowed(task.pause ?? restart.act)
  const runNow = allowed(task.runNow)
  const button = useRef<HTMLButtonElement>(null)
  const replicas = useReplicasList(service, button)
  return (
    <>
      {/* The list still opens at the hidden count. */}
      <span className={cn("contents", crowded && "max-sm:invisible max-sm:absolute max-sm:block")}>
        <ReplicasMenu project={project} service={service} list={replicas} onTab={onTab} />
      </span>
      {second ? <BarButton act={second} /> : null}
      <ServiceMenu
        {...shown}
        button={button}
        updatedAt={updatedAt}
        edit={edit}
        onDelete={onDelete}
        acts={[runNow, second]}
        onReplicas={crowded && replicas.shown ? replicas.openFromMenu : undefined}
      >
        <SiteItem url={url} service={service} always={back !== undefined} />
      </ServiceMenu>
      {runNow ? (
        <ActButton act={runNow} variant="secondary" className="max-sm:hidden" />
      ) : (
        <SiteButton
          url={url}
          back={back}
          pending={pending}
          failing={needsAttention(statusOf(service))}
        />
      )}
      {dialog}
      {task.dialog}
      {restart.dialog}
    </>
  )
}

/** The website while its button or its address gives way to something else. */
function SiteItem({ url, service, always }: { url?: string; service: Service; always: boolean }) {
  const t = useT()
  if (!url || !needsAttention(statusOf(service))) return null
  return (
    <MenuItem
      className={always ? undefined : "sm:hidden"}
      render={<a href={url} target="_blank" rel="noreferrer noopener" />}
    >
      <ArrowUpRightIcon aria-hidden="true" />
      {t("service.open")}
      <span className="sr-only"> {t("common.newTab")}</span>
    </MenuItem>
  )
}

function ServiceMenu({
  project,
  service,
  onTab,
  button,
  updatedAt,
  edit,
  onDelete,
  acts,
  onReplicas,
  children,
}: Shown &
  MenuProps & {
    button: Ref<HTMLButtonElement>
    /** The bar's buttons, which a phone has no room for. */
    acts: (Act | undefined)[]
    /** Opens the replicas on a phone, when their count is not in the bar. */
    onReplicas?: () => void
    children: ReactNode
  }) {
  const t = useT()
  const version = useNewVersion({ project, service, onTab })
  const update = allowed(version.act)
  return (
    <>
      <Menu>
        <MenuTrigger
          render={
            <Button
              ref={button}
              variant="secondary"
              size="icon"
              className="max-sm:order-last"
              aria-label={t("service.more")}
            />
          }
        >
          <DotsThreeIcon aria-hidden="true" />
        </MenuTrigger>
        <MenuContent className="min-w-64">
          <PhoneItems acts={acts} />
          {onReplicas ? (
            <MenuItem className="sm:hidden" onClick={onReplicas}>
              <StackIcon aria-hidden="true" />
              {t("pod.pods")}
            </MenuItem>
          ) : null}
          {children}
          <RefreshItem project={project} updatedAt={updatedAt} />
          {update ? <ActItem act={update} /> : null}
          <RenameItem edit={edit} />
          <CopyItems project={project} service={service} />
          <YamlItem project={project} root={workloadRef(service)} />
          <DocumentationItem service={service} />
          <DeleteItem project={project} service={service} onDelete={onDelete} />
        </MenuContent>
      </Menu>
      {version.dialog}
    </>
  )
}

function CopyItems({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const copyDiagnosis = async () => {
    try {
      const { text, onCopied } = await diagnosisCopy(t, project, service)
      await copyText(text, onCopied)
    } catch {
      toast.error(t("diagnosis.copyFailed"))
    }
  }
  const name = `${service.kind}/${service.name}`.toLowerCase()
  return (
    <>
      <MenuItem onClick={() => void copyDiagnosis()}>
        <CopyIcon aria-hidden="true" />
        {t("diagnosis.copy")}
      </MenuItem>
      <MenuItem onClick={() => void copyText(name, () => toast.success(t("common.copied")))}>
        <CopyIcon aria-hidden="true" />
        {t("service.copyName")}
      </MenuItem>
    </>
  )
}

function DocumentationItem({ service }: { service: Service }) {
  const t = useT()
  if (!service.documentation) return null
  return (
    <MenuItem render={<a href={service.documentation} target="_blank" rel="noreferrer noopener" />}>
      <ArrowSquareOutIcon aria-hidden="true" />
      {t("overview.documentation")}
      <span className="sr-only"> {t("common.newTab")}</span>
    </MenuItem>
  )
}

function DeleteItem({
  project,
  service,
  onDelete,
}: {
  project: string
  service: Service
  onDelete: () => void
}) {
  const t = useT()
  const gate = useGate(project, "deleteServices")
  const { tool } = service.provenance
  if (!gate.open) return null
  const item = (
    <MenuItem disabled={Boolean(tool)} onClick={onDelete}>
      <TrashIcon aria-hidden="true" />
      {t("service.delete")}
    </MenuItem>
  )
  return (
    <>
      <MenuSeparator />
      {tool ? <Tooltip content={t("common.managedByDetail", tool)}>{item}</Tooltip> : item}
    </>
  )
}
