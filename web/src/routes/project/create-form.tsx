import { getRouteApi } from "@tanstack/react-router"
import { useState } from "react"

import { ComposeForm } from "@/components/add/compose-form"
import { CreateHead } from "@/components/add/create-form"
import { DatabaseForm } from "@/components/add/database-form"
import { useChoose } from "@/components/add/entry-tile"
import { GitForm } from "@/components/add/git-form"
import { ImageForm } from "@/components/add/image-form"
import { addEntries, useAddChoices, type AddEntry } from "@/components/add/menu"
import { ObjectStorageForm } from "@/components/add/object-storage-form"
import { UploadForm } from "@/components/add/upload-form"
import { Viewer } from "@/components/add/viewer"
import { GateNote } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { ProjectDeleting, useDeletion } from "@/components/project-deleting"
import { useT, type Translate } from "@/i18n"
import { startOf, type AddWhat } from "@/lib/adding"
import { engineName } from "@/model/databases"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

const route = getRouteApi("/projects/$project/create/$what")

/** The form of one way to deploy a service, named as its entry on "Create service" is. */
export function CreateFormPage() {
  const { project } = route.useParams()
  const deleting = useDeletion(project)
  if (deleting) return <ProjectDeleting key={project} project={project} />
  return (
    <PageColumn width="content" gap="lg" className="my-6 md:my-8">
      <Page />
    </PageColumn>
  )
}

function Page() {
  const { project, what } = route.useParams()
  const t = useT()
  const choices = useAddChoices(project)
  const entry = choices && addEntries(choices, t).find((e) => e.what === what)
  if (!choices || (!entry && choices.reading))
    return <LoadingRows label={t("common.loading")} rows={4} />
  if (!entry) return <NoEntry what={what} unread={choices.unread} />
  return (
    <>
      <CreateHead project={project} title={titleOf(t, entry.what)} />
      {choices.none ? <Viewer project={project} /> : <Entry entry={entry} />}
    </>
  )
}

/** No such way to deploy, or it is not known whether the cluster has it. */
function NoEntry({ what, unread }: { what: string; unread?: Error }) {
  const { project } = route.useParams()
  const t = useT()
  return (
    <>
      <CreateHead
        project={project}
        title={unread ? t("project.entry.create") : t("deploy.unknown", what)}
      />
      {unread ? <Problem error={unread} /> : null}
    </>
  )
}

function Entry({ entry }: { entry: AddEntry }) {
  const { project } = route.useParams()
  if (!entry.gate.open) return <GateNote gate={entry.gate} />
  if (entry.why !== undefined) return <Lacks entry={entry} />
  return <Form project={project} what={entry.what} />
}

/** What the cluster lacks for this form, and its install when Zeabur has one. */
function Lacks({ entry }: { entry: AddEntry }) {
  const { project } = route.useParams()
  const t = useT()
  const install = useChoose(project)(entry)
  return (
    <Alert variant="info">
      <AlertDescription>
        <span className="flex flex-wrap items-center justify-between gap-3">
          {entry.why}
          {install ? (
            <Button size="sm" variant="outline" onClick={install}>
              {t("gap.install")}
            </Button>
          ) : null}
        </span>
      </AlertDescription>
    </Alert>
  )
}

function Form({ project, what }: { project: string; what: AddWhat }) {
  const [start] = useState(() => startOf(project, what))
  switch (what) {
    case "git":
      return <GitForm project={project} start={start} />
    case "upload":
      return <UploadForm project={project} />
    case "image":
      return <ImageForm project={project} start={start} />
    case "compose":
      return <ComposeForm project={project} />
    case "objectStorage":
      return <ObjectStorageForm project={project} />
    default:
      return <DatabaseForm project={project} engine={what} />
  }
}

function titleOf(t: Translate, what: AddWhat) {
  switch (what) {
    case "git":
    case "upload":
    case "image":
    case "compose":
    case "objectStorage":
      return t(`deploy.title.${what}`)
    default:
      return t("add.templateDeploy", engineName(what))
  }
}
