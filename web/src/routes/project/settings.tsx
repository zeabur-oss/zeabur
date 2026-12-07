import { useForm } from "@tanstack/react-form"
import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link } from "@tanstack/react-router"
import { lazy, Suspense, useState, type ReactNode } from "react"
import CaretDownIcon from "~icons/ph/caret-down"

import type { Schemas } from "@/api/client"
import { backupsQuery, namespaceQuery, projectQuery } from "@/api/queries"
import { rules } from "@/api/rules"
import { AccessDialog, AdoptButton } from "@/components/adopt"
import { CopyButton } from "@/components/bits"
import { FormField } from "@/components/form-field"
import { Notifications } from "@/components/notifications"
import { LoadingRows } from "@/components/page"
import { ProjectMembers } from "@/components/members/project-members"
import { GateTip, useGates } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { ProjectDeleting } from "@/components/project-deleting"
import { Problem } from "@/components/problem"
import { projectGlyphs } from "@/components/project-icon"
import { useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { BuildLimits } from "@/routes/project/build-limits"
import { NetworkSettings } from "@/routes/project/network-settings"
import {
  mayChange,
  projectIcons,
  projectPartsOf,
  type ProjectIconName,
  type ProjectPart,
} from "@/model/project"
import { Part, PartNav } from "@/components/part-nav"
import type { Service } from "@/model/service"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card, CardFooter, CardRow, SectionLabel } from "@zeabur-oss/design-system/components/card"
import { Input } from "@zeabur-oss/design-system/components/input"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@zeabur-oss/design-system/components/popover"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"
import { ToggleGroup, ToggleGroupItem } from "@zeabur-oss/design-system/components/toggle-group"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

const SharedVariables = lazy(() =>
  import("@/routes/project/shared-variables").then((m) => ({ default: m.SharedVariablesSection })),
)

type ClusterCoverage = Schemas.ClusterCoverage

const route = getRouteApi("/projects/$project/settings")

export function ProjectSettingsPage() {
  const { project } = route.useParams()
  const t = useT()
  const namespace = useQuery(namespaceQuery(project))
  const data = namespace.data
  return (
    <PageColumn width="content" gap="xl" className="mt-6 mb-20 md:mt-8">
      <PageHeader title={t("projectSettings.general")} />
      <ProjectDeleting project={project} />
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

export function ProjectSettings({ namespace }: { namespace: Schemas.ProjectNamespace }) {
  const t = useT()
  const project = namespace.name
  const reach = useQuery({ ...projectQuery(project), enabled: namespace.adopted }).data?.extensions
    ?.networkPolicy
  const backups = useQuery({ ...backupsQuery(project), enabled: namespace.adopted }).data?.cluster
  const parts = projectPartsOf(namespace, { network: !!reach, backups: !!backups })
  const shown = (part: ProjectPart) => parts.includes(part)
  return (
    <>
      <PartNav
        label={t("projectSettings.sections")}
        parts={parts}
        name={(part) => t(`projectPart.${part}`)}
      />
      <NamespacePart namespace={namespace} />
      {shown("services") ? <ServicesPart namespace={namespace} /> : null}
      {shown("network") ? (
        <Part id="network" label={t("projectPart.network")}>
          <NetworkSettings project={project} />
        </Part>
      ) : null}
      {backups ? (
        <Part id="backups" label={t("projectPart.backups")}>
          <ClusterBackups coverage={backups} />
        </Part>
      ) : null}
      {shown("notifications") ? (
        <Part id="notifications" label={t("projectPart.notifications")}>
          <Group label={t("notify.title")}>
            <Notifications project={project} />
          </Group>
        </Part>
      ) : null}
      {shown("danger") ? (
        <Part id="danger" label={t("projectPart.danger")}>
          <DangerZone project={project} />
        </Part>
      ) : null}
    </>
  )
}

/** The project's details, its Kubernetes namespace and who may use it. */
function NamespacePart({ namespace }: { namespace: Schemas.ProjectNamespace }) {
  const t = useT()
  const [help, setHelp] = useState(false)
  const readOnly = !mayChange(namespace)
  return (
    <Part id="namespace" label={t("projectPart.namespace")}>
      <div className="flex flex-col gap-8">
        {namespace.adopted ? (
          <Group label={t("projectSettings.basic")}>
            {readOnly ? (
              <p className="mb-3 flex flex-wrap items-center gap-2 text-sm text-secondary">
                {t("projectSettings.readOnly")}
                <Button size="sm" variant="link" onClick={() => setHelp(true)}>
                  {t("projectSettings.getAccess")}
                </Button>
              </p>
            ) : null}
            <DetailsForm
              // A new form when the saved details change, so it starts from them.
              key={JSON.stringify([namespace.displayName, namespace.description, namespace.icon])}
              namespace={namespace}
              readOnly={readOnly}
            />
          </Group>
        ) : null}
        <NamespaceGroup namespace={namespace} />
        <ProjectMembers namespace={namespace} />
      </div>
      {help ? (
        <AccessDialog
          namespace={namespace.name}
          adopted={namespace.adopted}
          manage={false}
          guarded={namespace.labelsGuarded}
          onClose={() => setHelp(false)}
        />
      ) : null}
    </Part>
  )
}

/** What applies to every service of the project: shared variables, build limits, batch actions. */
function ServicesPart({ namespace }: { namespace: Schemas.ProjectNamespace }) {
  const t = useT()
  return (
    <Part id="services" label={t("projectPart.services")}>
      <div className="flex flex-col gap-8">
        <Suspense fallback={<LoadingRows label={t("common.loading")} rows={2} />}>
          <SharedVariables project={namespace.name} />
        </Suspense>
        <BuildLimits
          // A new form when the saved limits change, so it starts from them.
          key={JSON.stringify([namespace.buildMemory, namespace.buildCpu])}
          namespace={namespace}
        />
        <BatchActions project={namespace.name} />
      </div>
    </Part>
  )
}

/** The Kubernetes namespace behind the project, and whether Zeabur shows it. */
function NamespaceGroup({ namespace }: { namespace: Schemas.ProjectNamespace }) {
  const t = useT()
  return (
    <Group label={t("projectSettings.namespaceGroup")}>
      <Card variant="list">
        <CardRow
          label={t("projectSettings.namespace")}
          description={t("projectSettings.namespaceHint")}
        >
          <span className="flex items-center gap-1 font-mono text-sm" translate="no">
            {namespace.name}
            <CopyButton value={namespace.name} />
          </span>
        </CardRow>
        {namespace.adopted && !namespace.system ? null : (
          <CardRow
            label={t("projectSettings.shown")}
            description={
              namespace.system ? t("projectSettings.system") : t("projectSettings.shownNo")
            }
          >
            {namespace.system ? null : <AdoptButton namespace={namespace.name} adopted={false} />}
          </CardRow>
        )}
      </Card>
    </Group>
  )
}

function DangerZone({ project }: { project: string }) {
  const t = useT()
  return (
    <Group label={t("projectSettings.danger")}>
      <Card variant="list">
        <CardRow label={t("projectSettings.remove")} description={t("projectSettings.removeHint")}>
          <AdoptButton
            namespace={project}
            adopted
            variant="destructive"
            label={t("projectSettings.removeAction")}
          />
        </CardRow>
        <CardRow label={t("projectSettings.delete")} description={t("projectSettings.deleteHint")}>
          <DeleteProjectButton project={project} />
        </CardRow>
      </Card>
    </Group>
  )
}

function DeleteProjectButton({ project }: { project: string }) {
  const t = useT()
  const planner = usePlanner(project)
  return (
    <>
      <Button
        variant="destructive"
        size="sm"
        onClick={() =>
          planner.plan({
            title: t("title.deleteProject", project),
            changes: [{ op: "deleteProject" }],
          })
        }
      >
        {t("projectSettings.deleteAction")}
      </Button>
      {planner.dialog}
    </>
  )
}

function Group({ label, children }: { label: string; children: ReactNode }) {
  return (
    <section>
      <SectionLabel>{label}</SectionLabel>
      {children}
    </section>
  )
}

function DetailsForm({
  namespace,
  readOnly,
}: {
  namespace: Schemas.ProjectNamespace
  readOnly: boolean
}) {
  const t = useT()
  const planner = usePlanner(namespace.name)
  const initial = {
    displayName: namespace.displayName ?? "",
    description: namespace.description ?? "",
    icon: (namespace.icon ?? undefined) as ProjectIconName | undefined,
  }
  const form = useForm({
    defaultValues: initial,
    onSubmit: ({ value }) =>
      planner.plan({
        title: t("title.details", namespace.name),
        changes: [
          {
            op: "details",
            displayName: value.displayName.trim() || undefined,
            description: value.description.trim() || undefined,
            icon: value.icon,
          },
        ],
      }),
  })
  const atMost =
    (max: number) =>
    ({ value }: { value: string }) =>
      [...value.trim()].length > max ? t("projectSettings.tooLong", max) : undefined
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault()
        if (!readOnly) void form.handleSubmit()
      }}
    >
      <Card variant="list">
        <form.Field name="icon">
          {(f) => (
            <CardRow label={t("projectSettings.icon")} description={t("projectSettings.iconHint")}>
              <IconPicker value={f.state.value} onChange={f.handleChange} disabled={readOnly} />
            </CardRow>
          )}
        </form.Field>
        <form.Field
          name="displayName"
          validators={{ onChange: atMost(rules["Change.details.displayName"].maxLength) }}
        >
          {(f) => (
            <CardRow
              label={t("projectSettings.name")}
              description={t("projectSettings.nameHint", namespace.name)}
              className="max-sm:items-stretch"
            >
              <FormField
                label={t("projectSettings.name")}
                hideLabel
                errors={f.state.meta.errors}
                className="w-full sm:w-80"
              >
                <Input
                  value={f.state.value}
                  placeholder={namespace.name}
                  disabled={readOnly}
                  onChange={(event) => f.handleChange(event.target.value)}
                  onBlur={f.handleBlur}
                />
              </FormField>
            </CardRow>
          )}
        </form.Field>
        <form.Field
          name="description"
          validators={{ onChange: atMost(rules["Change.details.description"].maxLength) }}
        >
          {(f) => (
            <CardRow
              label={t("projectSettings.description")}
              description={t("projectSettings.descriptionHint")}
              align="start"
              className="max-sm:items-stretch"
            >
              <FormField
                label={t("projectSettings.description")}
                hideLabel
                errors={f.state.meta.errors}
                className="w-full sm:w-80"
              >
                <Textarea
                  value={f.state.value}
                  rows={3}
                  disabled={readOnly}
                  onChange={(event) => f.handleChange(event.target.value)}
                  onBlur={f.handleBlur}
                />
              </FormField>
            </CardRow>
          )}
        </form.Field>
        {readOnly ? null : (
          <form.Subscribe
            selector={(s) =>
              [
                s.values.displayName.trim() !== initial.displayName ||
                  s.values.description.trim() !== initial.description ||
                  s.values.icon !== initial.icon,
              ] as const
            }
          >
            {([changed]) =>
              changed ? (
                <CardFooter className="justify-end">
                  <Button type="button" variant="ghost" size="sm" onClick={() => form.reset()}>
                    {t("draft.discard")}
                  </Button>
                  <Button type="submit" size="sm">
                    {t("action.saveDetails")}
                  </Button>
                </CardFooter>
              ) : null
            }
          </form.Subscribe>
        )}
      </Card>
      {planner.dialog}
    </form>
  )
}

function IconPicker({
  value,
  onChange,
  disabled,
}: {
  value?: ProjectIconName
  onChange: (icon: ProjectIconName | undefined) => void
  disabled: boolean
}) {
  const t = useT()
  const Current = projectGlyphs[value ?? "folder"]
  return (
    <span className="flex items-center gap-3">
      <span className="flex size-9 items-center justify-center rounded-lg border border-main bg-secondary text-main">
        <Current aria-hidden="true" className="size-4.5" />
      </span>
      <Popover>
        <PopoverTrigger
          render={<Button type="button" variant="outline" size="sm" disabled={disabled} />}
        >
          {t("projectSettings.changeIcon")}
          <CaretDownIcon aria-hidden="true" data-icon="inline-end" />
        </PopoverTrigger>
        <PopoverContent align="end" className="w-64">
          <ToggleGroup
            aria-label={t("projectSettings.icon")}
            value={value ? [value] : []}
            onValueChange={(next) => {
              const choice = next[0]
              onChange(projectIcons.find((name) => name === choice))
            }}
            variant="outline"
            className="flex-wrap"
          >
            {projectIcons.map((name) => {
              const Glyph = projectGlyphs[name]
              return (
                <ToggleGroupItem
                  key={name}
                  value={name}
                  aria-label={t(`icon.${name}`)}
                  title={t(`icon.${name}`)}
                  variant="outline"
                >
                  <Glyph aria-hidden="true" />
                </ToggleGroupItem>
              )
            })}
          </ToggleGroup>
        </PopoverContent>
      </Popover>
    </span>
  )
}

const restartable = (s: Service) =>
  s.kind === "Deployment" || s.kind === "StatefulSet" || s.kind === "DaemonSet"

/** Pausing skips what another tool manages: it would scale it back. */
function BatchActions({ project }: { project: string }) {
  const t = useT()
  const view = useQuery(projectQuery(project))
  const planner = usePlanner(project)
  const gates = useGates(project)
  const services = view.data?.services ?? []
  const running = services.filter(
    (s) => (s.kind === "Deployment" || s.kind === "StatefulSet") && (s.replicas?.desired ?? 0) > 0,
  )
  const pausable = running.filter((s) => !s.provenance.tool)
  const skipped = running.flatMap((s) =>
    s.provenance.tool ? [{ name: s.name, tool: s.provenance.tool }] : [],
  )
  const restarting = services.filter(restartable)
  if (services.length === 0) return null
  return (
    <Group label={t("projectSettings.batch")}>
      <Card variant="list">
        <CardRow
          label={t("projectSettings.pauseAll")}
          description={t("projectSettings.pauseAllHint")}
        >
          <GateTip gate={gates("scale")}>
            <Button
              variant="outline"
              size="sm"
              disabled={pausable.length === 0}
              onClick={() =>
                planner.plan({
                  title: t("title.pauseAll", project),
                  skipped,
                  changes: pausable.map((s) => ({
                    op: "scale" as const,
                    workload: { kind: s.kind, name: s.name },
                    replicas: 0,
                  })),
                })
              }
            >
              {t("projectSettings.pause")}
            </Button>
          </GateTip>
        </CardRow>
        <CardRow
          label={t("projectSettings.restartAll")}
          description={t("projectSettings.restartAllHint")}
        >
          <GateTip gate={gates("changeServices")}>
            <Button
              variant="outline"
              size="sm"
              disabled={restarting.length === 0}
              onClick={() =>
                planner.plan({
                  title: t("title.restartAll", project),
                  changes: restarting.map((s) => ({
                    op: "restart" as const,
                    workload: { kind: s.kind, name: s.name },
                  })),
                })
              }
            >
              {t("ops.restart")}
            </Button>
          </GateTip>
        </CardRow>
      </Card>
      {planner.dialog}
    </Group>
  )
}

/** Whether the cluster's Velero backups cover the project. */
function ClusterBackups({ coverage }: { coverage: ClusterCoverage }) {
  const t = useT()
  const { locale } = useI18n()
  const line = (() => {
    switch (coverage.type) {
      case "noVelero":
        return t("clusterBackups.project.noVelero")
      case "notCovered":
        return t("clusterBackups.project.notCovered")
      case "waiting":
        return t("clusterBackups.project.waiting")
      case "last": {
        const ago = coverage.at ? formatAgo(coverage.at, locale) : "—"
        return coverage.outcome === "failed"
          ? t("clusterBackups.project.lastFailed", ago)
          : t("clusterBackups.project.last", ago)
      }
    }
  })()
  return (
    <Group label={t("backups.title")}>
      <Card variant="list">
        <CardRow label={t("clusterBackups.project.label")} description={line}>
          <Link
            to="/cluster/backups"
            className={buttonVariants({ variant: "outline", size: "sm" })}
          >
            {t("clusterBackups.project.open")}
          </Link>
        </CardRow>
      </Card>
    </Group>
  )
}
