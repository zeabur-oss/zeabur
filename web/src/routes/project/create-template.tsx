import { useQuery } from "@tanstack/react-query"
import { getRouteApi } from "@tanstack/react-router"
import { useState } from "react"

import { reading, unreadWhy } from "@/api/client"
import { clusterQuery } from "@/api/queries/cluster"
import { deployedTemplatesQuery, templatesQuery } from "@/api/queries/create"
import type { DeployedTemplate } from "@/api/zeabur"
import { CreateHead } from "@/components/add/create-form"
import { useAddChoices } from "@/components/add/menu"
import { DeployTemplate, UpgradeTemplate } from "@/components/add/template-form"
import { Viewer } from "@/components/add/viewer"
import { Segmented } from "@/components/bits"
import { FormField } from "@/components/form-field"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { ProjectDeleting, useDeletion } from "@/components/project-deleting"
import { useT } from "@/i18n"
import { isCopyName, type AppTemplate } from "@/model/app-templates"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { Select } from "@zeabur-oss/design-system/components/select"

const route = getRouteApi("/projects/$project/create/template/$template")

export function TemplatePage() {
  const { project } = route.useParams()
  const deleting = useDeletion(project)
  if (deleting) return <ProjectDeleting key={project} project={project} />
  return (
    <PageColumn width="content" gap="lg" className="my-6 md:my-8">
      <Template />
    </PageColumn>
  )
}

function Template() {
  const { project, template: id } = route.useParams()
  const t = useT()
  const templates = useQuery(templatesQuery)
  // Its domains and certificate issuer decide what the form offers.
  const cluster = useQuery(clusterQuery)
  const choices = useAddChoices(project)
  const unread = unreadWhy(templates) ?? unreadWhy(cluster)
  if (unread)
    return (
      <>
        <CreateHead project={project} title={id} />
        <Problem error={unread} />
      </>
    )
  if (!templates.data || !cluster.data || !choices)
    return <LoadingRows label={t("common.loading")} rows={4} />
  const template = templates.data.items.find((item) => item.id === id)
  if (!template) return <CreateHead project={project} title={t("deploy.unknownTemplate", id)} />
  if (choices.image) return <Copies project={project} template={template} />
  return (
    <>
      <CreateHead project={project} title={template.name} />
      <Viewer project={project} />
    </>
  )
}

/** Deploys the template, or upgrades the copy the project holds. */
function Copies({ project, template }: { project: string; template: AppTemplate }) {
  const t = useT()
  const installs = useQuery({ ...deployedTemplatesQuery(project), refetchOnMount: "always" })
  const read = reading(installs)
  if (!installs.isFetchedAfterMount || read.state === "loading")
    return <LoadingRows label={t("common.loading")} rows={4} />
  if (read.state === "failed")
    return (
      <>
        <CreateHead project={project} title={template.name} />
        <Problem error={read.error} />
      </>
    )
  const copies = read.data.items.filter((d) => d.template === template.id)
  return <CopyForm project={project} template={template} found={copies} />
}

/** A template with a name of its own can be deployed again; any other has one copy in a project, so
 * its form is the upgrade's. The copies are those the page opened with (`found`): the one a deploy
 * makes does not turn its form into an upgrade. */
function CopyForm({
  project,
  template,
  found,
}: {
  project: string
  template: AppTemplate
  found: DeployedTemplate[]
}) {
  const t = useT()
  const [copies] = useState(found)
  const [instance, setInstance] = useState(copies.at(0)?.instance)
  const [creating, setCreating] = useState(false)
  const installed = creating ? undefined : copies.find((d) => d.instance === instance)
  return (
    <>
      <CreateHead
        project={project}
        title={t(installed ? "add.templateUpgrade" : "add.templateDeploy", template.name)}
      />
      {copies.length > 0 ? (
        <CopyChoice
          template={template}
          copies={copies}
          value={installed}
          onCreate={setCreating}
          onChange={setInstance}
        />
      ) : null}
      {installed ? (
        <UpgradeTemplate
          key={installed.instance}
          project={project}
          template={template}
          installed={installed}
        />
      ) : (
        <DeployTemplate
          project={project}
          template={template}
          existing={copies.map((c) => c.instance)}
        />
      )}
    </>
  )
}

function CopyChoice({
  template,
  copies,
  value,
  onCreate,
  onChange,
}: {
  template: AppTemplate
  copies: DeployedTemplate[]
  /** The copy the form upgrades; none while it makes a new one. */
  value?: DeployedTemplate
  onCreate: (create: boolean) => void
  onChange: (instance: string) => void
}) {
  const t = useT()
  if (!template.inputs.some(isCopyName))
    return (
      <Alert variant="info">
        <AlertDescription>{t("deploy.oneCopy", template.name)}</AlertDescription>
      </Alert>
    )
  return (
    <div className="flex flex-col items-start gap-3">
      <Segmented
        label={t("add.copyAction")}
        value={value ? "update" : "create"}
        options={[
          { value: "update", label: t("add.updateCopy") },
          { value: "create", label: t("add.newCopy") },
        ]}
        onChange={(mode) => onCreate(mode === "create")}
      />
      {value && copies.length > 1 ? (
        <FormField label={t("add.templateCopy")}>
          <Select
            size="sm"
            value={value.instance}
            translate="no"
            onValueChange={onChange}
            items={copies.map((c) => ({ value: c.instance, label: c.instance }))}
          />
        </FormField>
      ) : (
        <p className="type-body text-secondary">
          {value ? t("add.updateTarget", value.instance) : t("add.copyHint")}
        </p>
      )}
    </div>
  )
}
