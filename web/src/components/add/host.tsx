import { installedEngines, NewDatabaseDrawer, useDatabases } from "@/components/databases"
import { ComposeDrawer } from "@/components/add/compose-drawer"
import { NewObjectStorageDrawer, useObjectStorage } from "@/components/object-storage"
import { GitDrawer } from "@/components/add/git-drawer"
import { ImageDrawer } from "@/components/add/image-drawer"
import { TemplateDrawer } from "@/components/add/template-drawer"
import { UploadDrawer } from "@/components/add/upload-drawer"
import { adding, type Adding } from "@/lib/adding"
import type { Engine } from "@/model/databases"

/** The form of a new service, wherever it was opened from. */
export function AddHost({ add }: { add: Adding }) {
  const { project } = add
  const close = () => adding.set(null)
  if (add.what === "template")
    return <TemplateDrawer project={project} template={add.template} onClose={close} />
  const { what, start } = add
  if (what === "image") return <ImageDrawer project={project} start={start} onClose={close} />
  if (what === "git") return <GitDrawer project={project} start={start} onClose={close} />
  if (what === "upload") return <UploadDrawer project={project} onClose={close} />
  if (what === "compose") return <ComposeDrawer project={project} onClose={close} />
  if (what === "objectStorage") return <ObjectStorageForm project={project} onClose={close} />
  return <DatabaseForm project={project} engine={what} onClose={close} />
}

function DatabaseForm({
  project,
  engine,
  onClose,
}: {
  project: string
  engine: Engine
  onClose: () => void
}) {
  const data = useDatabases(project).data
  if (!data) return null
  return (
    <NewDatabaseDrawer
      project={project}
      engines={installedEngines(data)}
      engine={engine}
      taken={data.items.map((d) => d.name)}
      onClose={onClose}
    />
  )
}

function ObjectStorageForm({ project, onClose }: { project: string; onClose: () => void }) {
  const data = useObjectStorage(project).data
  if (!data) return null
  return (
    <NewObjectStorageDrawer
      project={project}
      taken={data.items.map((s) => s.name)}
      onClose={onClose}
    />
  )
}
