import { Card, CardRow } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"
import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link, Navigate, useLocation } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"

import { unreadWhy, isStatus, type Schemas, isUnread } from "@/api/client"
import { namespaceQuery, projectQuery } from "@/api/queries"
import { membersQuery } from "@/api/members"
import { AccessDialog, AdoptButton } from "@/components/adopt"
import { CopyButton } from "@/components/bits"
import { useGate } from "@/components/gate"
import { Notifications } from "@/components/notifications"
import { useAnchor } from "@/components/part-nav"
import { LoadingRows } from "@/components/page"
import { bounded } from "@/components/plan/groups"
import { Problem } from "@/components/problem"
import { useT, type Translate } from "@/i18n"
import { useProjectSummary } from "@/lib/project-name"
import { isRefused, listItems, unreadError } from "@/lib/status"
import { memberName, projectPeople } from "@/model/members"
import { buildNumber, mayAdopt, mayChange } from "@/model/project"
import { reachOf } from "@/model/project-reach"
import { BuildDrawer } from "@/routes/project/build-limits"
import { ProjectDetails } from "@/routes/project/details"
import { ReachDrawer, reachText } from "@/routes/project/network-settings"
import { StopProject } from "@/routes/project/stop"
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
    <PageColumn width="content" className="my-6 md:my-8">
      <PageHeader title={t("project.entry.settings")} />
      {namespace.isPending ? (
        <LoadingRows label={t("common.loading")} rows={4} />
      ) : isUnread(namespace) ? (
        <Problem error={namespace.error} />
      ) : data ? (
        <ProjectSettings namespace={data} />
      ) : null}
    </PageColumn>
  )
}

/** What a person decides about the project. */
export function ProjectSettings({ namespace }: { namespace: Schemas.ProjectNamespace }) {
  const t = useT()
  const project = namespace.name
  const readOnly = !mayChange(namespace)
  const notifications = useAnchor<HTMLDivElement>("project-notifications")
  // A build that ran out of memory links to the limits themselves.
  const asked = useLocation({ select: (l) => l.hash })
  return (
    <>
      {readOnly ? <ReadOnlyNote namespace={namespace} /> : null}
      <ProjectDetails namespace={namespace} readOnly={readOnly} />
      <Members project={project} />
      <div ref={notifications} id="project-notifications" className="scroll-mt-6">
        <Notifications project={project} title={t("projectSettings.notify")} />
      </div>
      <Section title={t("projectSettings.advanced")}>
        <Card>
          <ConnectionsRow project={project} asked={asked === "connections"} />
          <EditRow
            title={t("projectSettings.build")}
            sub={buildText(t, namespace)}
            editable={mayAdopt(namespace)}
            asked={asked === "builds"}
          >
            {(close) => <BuildDrawer namespace={namespace} onClose={close} />}
          </EditRow>
          <NamespaceRow name={project} />
          {namespace.system ? (
            <CardRow label={t("projectSettings.shown")} description={t("projectSettings.system")}>
              {namespace.adopted ? (
                <AdoptButton
                  namespace={project}
                  adopted
                  label={t("projectSettings.removeAction")}
                />
              ) : null}
            </CardRow>
          ) : null}
        </Card>
      </Section>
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
      <Button variant="ghost" onClick={() => setHelp(true)}>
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
  const members = useQuery(membersQuery)
  const { data } = members
  const error = unreadWhy(members)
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
    <Section title={t("projectSettings.who")}>
      <Card>
        <CardRow
          label={
            people
              ? t("projectSettings.members", people.length)
              : t("projectSettings.membersUnread")
          }
          description={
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
            className={buttonVariants({ variant: "secondary" })}
          >
            {t(
              data?.canManage?.denied
                ? "projectSettings.seeMembers"
                : "projectSettings.manageMembers",
            )}
          </Link>
        </CardRow>
      </Card>
    </Section>
  )
}

function ConnectionsRow({ project, asked }: { project: string; asked: boolean }) {
  const t = useT()
  const reach = useQuery(projectQuery(project)).data?.extensions?.networkPolicy
  const gate = useGate(project, "changeNetworkPolicies")
  if (!reach) return null
  return (
    <EditRow
      title={t("projectSettings.reach")}
      sub={reachText(t, reachOf(reach))}
      editable={gate.open}
      asked={asked}
    >
      {(close) => <ReachDrawer project={project} reach={reach} onClose={close} />}
    </EditRow>
  )
}

function buildText(t: Translate, { buildMemory, buildCpu }: Schemas.ProjectNamespace) {
  const most = [
    ...(buildMemory
      ? [t("projectSettings.memoryOf", buildNumber("buildMemory", buildMemory))]
      : []),
    ...(buildCpu ? [t("projectSettings.cpuOf", buildNumber("buildCpu", buildCpu))] : []),
  ]
  return most.length > 0
    ? t("projectSettings.buildAtMost", most)
    : t("projectSettings.buildDefault")
}

/** A row that says what is set, and the drawer that changes it. */
function EditRow({
  title,
  sub,
  editable,
  asked = false,
  children,
}: {
  title: string
  sub: string
  /** Whether the address asks for this row's drawer. */
  asked?: boolean
  editable: boolean
  children: (close: () => void) => ReactNode
}) {
  const t = useT()
  const [open, setOpen] = useState(asked && editable)
  if (!editable) return <CardRow label={title} description={sub} />
  return (
    <CardRow label={title} description={sub}>
      <Button
        variant="secondary"
        aria-label={t("projectSettings.editOf", title)}
        onClick={() => setOpen(true)}
      >
        {t("projectSettings.edit")}
      </Button>
      {open ? children(() => setOpen(false)) : null}
    </CardRow>
  )
}

function NamespaceRow({ name }: { name: string }) {
  const t = useT()
  return (
    <CardRow
      label={t("projectSettings.namespace")}
      description={t("projectSettings.namespaceHint")}
    >
      <span className="flex shrink-0 items-center gap-1 type-mono text-main" translate="no">
        {name}
        <CopyButton value={name} of={t("projectSettings.namespace")} />
      </span>
    </CardRow>
  )
}
