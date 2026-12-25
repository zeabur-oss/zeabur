import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link, Navigate, useLocation } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"

import { isStatus, type Schemas } from "@/api/client"
import { backupsQuery, namespaceQuery, projectQuery } from "@/api/queries"
import { membersQuery } from "@/api/members"
import { AccessDialog, AdoptButton } from "@/components/adopt"
import { CopyButton } from "@/components/bits"
import { GateTip, useGates } from "@/components/gate"
import { Notifications } from "@/components/notifications"
import { LoadingRows } from "@/components/page"
import { bounded } from "@/components/plan/groups"
import { FormDrawer } from "@/components/plan/plan-drawer"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { SettingsGroup } from "@/components/setting-rows"
import { useI18n, useT, type Translate } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { useProjectSummary } from "@/lib/project-name"
import { isRefused, listItems, unreadError } from "@/lib/status"
import { memberName, projectPeople } from "@/model/members"
import { mayChange } from "@/model/project"
import type { Service } from "@/model/service"
import { BuildLimits } from "@/routes/project/build-limits"
import { ProjectDetails } from "@/routes/project/details"
import { NetworkSettings } from "@/routes/project/network-settings"
import { StopProject } from "@/routes/project/stop"
import { GroupRow } from "@/components/group"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"

const route = getRouteApi("/projects/$project/settings")

export function ProjectSettingsPage() {
  const { project } = route.useParams()
  const t = useT()
  const namespace = useQuery(namespaceQuery(project))
  const data = namespace.data
  const deleting = useProjectSummary(project)?.deleting
  if (deleting) return <Navigate to="/projects/$project" params={{ project }} replace />
  return (
    <PageColumn width="content" gap="lg" className="my-6 md:my-8">
      <PageHeader title={t("project.entry.settings")} />
      {namespace.isPending ? (
        <LoadingRows label={t("common.loading")} rows={4} />
      ) : namespace.isError ? (
        <Problem error={namespace.error} />
      ) : data ? (
        <ProjectSettings namespace={data} />
      ) : null}
    </PageColumn>
  )
}

/** What a person decides about the project. A namespace that is not a project has only its name and
 * the way to make it one. */
export function ProjectSettings({ namespace }: { namespace: Schemas.ProjectNamespace }) {
  const t = useT()
  const project = namespace.name
  const readOnly = !mayChange(namespace)
  if (!namespace.adopted)
    return (
      <SettingsGroup title={t("projectSettings.advanced")}>
        <NamespaceRow name={project} />
        <ShownRow namespace={namespace} />
      </SettingsGroup>
    )
  return (
    <>
      {readOnly ? <ReadOnlyNote namespace={namespace} /> : null}
      <ProjectDetails namespace={namespace} readOnly={readOnly} />
      <Members project={project} />
      <Notifications project={project} title={t("projectSettings.notify")} />
      <SettingsGroup title={t("projectSettings.advanced")}>
        <ConnectionsRow project={project} />
        <BuildRow namespace={namespace} />
        <ClusterBackupsRow project={project} />
        <RestartRow project={project} />
        <NamespaceRow name={project} />
        {namespace.system ? <ShownRow namespace={namespace} /> : null}
      </SettingsGroup>
      {namespace.system || namespace.deleting ? null : <StopProject project={project} />}
    </>
  )
}

function ReadOnlyNote({ namespace }: { namespace: Schemas.ProjectNamespace }) {
  const t = useT()
  const [help, setHelp] = useState(false)
  return (
    <p className="flex flex-wrap items-center gap-2 text-sm text-secondary">
      {t("projectSettings.readOnly")}
      <Button size="sm" variant="link" onClick={() => setHelp(true)}>
        {t("projectSettings.getAccess")}
      </Button>
      {help ? (
        <AccessDialog
          namespace={namespace.name}
          manage={false}
          guarded={namespace.labelsGuarded}
          onClose={() => setHelp(false)}
        />
      ) : null}
    </p>
  )
}

/** Who can open the project. Nothing for a person who may not read the members, and nothing without
 * Zeabur Identity, which keeps them. */
function Members({ project }: { project: string }) {
  const { data, error } = useQuery(membersQuery)
  if (isStatus(error, 403) || isRefused(unreadError(data?.items))) return null
  if (error) return <MembersCard project={project} />
  return data?.installed ? <MembersCard project={project} data={data} /> : null
}

/** Without the members, it says that they could not be read; the page says why. */
function MembersCard({ project, data }: { project: string; data?: Schemas.MembersView }) {
  const t = useT()
  const members = listItems(data?.items)
  const people = members && projectPeople(members, project)
  return (
    <SettingsGroup title={t("projectSettings.who")}>
      <GroupRow
        title={
          people ? t("projectSettings.members", people.length) : t("projectSettings.membersUnread")
        }
        sub={
          people &&
          bounded(
            t,
            people.map(({ member }) => memberName(member)),
          ).text
        }
      >
        <Link
          to="/projects/$project/settings/members"
          params={{ project }}
          className={buttonVariants({ variant: "outline", size: "sm" })}
        >
          {t(
            data?.canManage?.denied
              ? "projectSettings.seeMembers"
              : "projectSettings.manageMembers",
          )}
        </Link>
      </GroupRow>
    </SettingsGroup>
  )
}

function ConnectionsRow({ project }: { project: string }) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const reach = useQuery(projectQuery(project)).data?.extensions?.networkPolicy
  if (!reach) return null
  const allowed = reach.allowedNamespaces.map((a) => a.namespace)
  const now = !reach.projectPolicy
    ? t("projectSettings.reachAll")
    : allowed.length > 0
      ? t("projectSettings.reachSome", bounded(t, allowed).text)
      : t("projectSettings.reachNone")
  const title = t("projectSettings.reach")
  return (
    <EditRow title={title} sub={now} open={open} onOpen={setOpen}>
      <NetworkSettings project={project} />
    </EditRow>
  )
}

function buildText(t: Translate, { buildMemory, buildCpu }: Schemas.ProjectNamespace) {
  const most = [
    ...(buildMemory ? [t("projectSettings.memoryOf", buildMemory)] : []),
    ...(buildCpu ? [t("projectSettings.cpuOf", buildCpu)] : []),
  ]
  return most.length > 0
    ? t("projectSettings.buildAtMost", most)
    : t("projectSettings.buildDefault")
}

function BuildRow({ namespace }: { namespace: Schemas.ProjectNamespace }) {
  const t = useT()
  // A build that ran out of memory links to the limits themselves.
  const asked = useLocation({ select: (l) => l.hash === "builds" })
  const [open, setOpen] = useState(asked)
  return (
    <EditRow
      title={t("projectSettings.build")}
      sub={buildText(t, namespace)}
      open={open}
      onOpen={setOpen}
    >
      <BuildLimits namespace={namespace} />
    </EditRow>
  )
}

/** A row that says what is set, and the drawer that changes it. */
function EditRow({
  title,
  sub,
  open,
  onOpen,
  children,
}: {
  title: string
  sub: string
  open: boolean
  onOpen: (open: boolean) => void
  children: ReactNode
}) {
  const t = useT()
  return (
    <GroupRow title={title} sub={sub}>
      <Button
        variant="outline"
        size="sm"
        aria-label={t("projectSettings.editOf", title)}
        onClick={() => onOpen(true)}
      >
        {t("projectSettings.edit")}
      </Button>
      {open ? (
        <FormDrawer
          title={title}
          onClose={() => onOpen(false)}
          footer={
            <Button size="sm" variant="outline" onClick={() => onOpen(false)}>
              {t("common.close")}
            </Button>
          }
        >
          {children}
        </FormDrawer>
      ) : null}
    </GroupRow>
  )
}

/** Whether the cluster's Velero backups cover the project. */
function ClusterBackupsRow({ project }: { project: string }) {
  const t = useT()
  const { locale } = useI18n()
  const coverage = useQuery(backupsQuery(project)).data?.cluster
  if (!coverage) return null
  return (
    <GroupRow title={t("clusterBackups.project.label")} sub={coverageText(t, locale, coverage)}>
      <Link to="/cluster/backups" className={buttonVariants({ variant: "outline", size: "sm" })}>
        {t("clusterBackups.project.open")}
      </Link>
    </GroupRow>
  )
}

function coverageText(t: Translate, locale: string, coverage: Schemas.ClusterCoverage): string {
  if (coverage.type !== "last") return t(`clusterBackups.project.${coverage.type}`)
  const ago = coverage.at ? formatAgo(coverage.at, locale) : "—"
  return coverage.outcome === "failed"
    ? t("clusterBackups.project.lastFailed", ago)
    : t("clusterBackups.project.last", ago)
}

const restartable = (s: Service) =>
  s.kind === "Deployment" || s.kind === "StatefulSet" || s.kind === "DaemonSet"

function RestartRow({ project }: { project: string }) {
  const t = useT()
  const services = useQuery(projectQuery(project)).data?.services.filter(restartable) ?? []
  const planner = usePlanner(project)
  const gate = useGates(project)("changeServices")
  if (services.length === 0) return null
  return (
    <GroupRow title={t("projectSettings.restartAll")} sub={t("projectSettings.restartAllHint")}>
      <GateTip gate={gate}>
        <Button
          variant="outline"
          size="sm"
          onClick={() =>
            planner.plan({
              title: t("title.restartAll", project),
              changes: services.map((s) => ({
                op: "restart" as const,
                workload: { kind: s.kind, name: s.name },
              })),
            })
          }
        >
          {t("ops.restart")}
        </Button>
      </GateTip>
      {planner.dialog}
    </GroupRow>
  )
}

function NamespaceRow({ name }: { name: string }) {
  const t = useT()
  return (
    <GroupRow title={t("projectSettings.namespace")} sub={t("projectSettings.namespaceHint")}>
      <span className="flex shrink-0 items-center gap-1 type-mono text-main" translate="no">
        {name}
        <CopyButton value={name} of={t("projectSettings.namespace")} />
      </span>
    </GroupRow>
  )
}

/** Whether Zeabur shows the namespace as a project. */
function ShownRow({ namespace }: { namespace: Schemas.ProjectNamespace }) {
  const t = useT()
  return (
    <GroupRow
      title={t("projectSettings.shown")}
      sub={namespace.system ? t("projectSettings.system") : t("projectSettings.shownNo")}
    >
      {namespace.system ? null : <AdoptButton namespace={namespace.name} adopted={false} />}
    </GroupRow>
  )
}
