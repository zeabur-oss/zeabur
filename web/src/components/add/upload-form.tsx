import { useNavigate, useRouter } from "@tanstack/react-router"
import { useRef, useState } from "react"

import {
  BuiltAsked,
  BuiltMore,
  BuiltPublic,
  builtForm,
  ServiceNameField,
  useBuiltFields,
} from "@/components/add/built-service"
import { useCheck } from "@/components/add/check"
import { CreateForm, madeDomain } from "@/components/add/create-form"
import { FolderDrop, useFolder } from "@/components/add/folder-drop"
import { useDeploy } from "@/components/plan/deploy"
import { useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { dockerfileAt } from "@/model/git-service"
import {
  createUploadService,
  newUploadService,
  uploadProblems,
  type UploadService,
} from "@/model/upload-service"
import { newRequest, startUpload } from "@/model/upload"

/** "Upload a folder": Zeabur Builder's Build and the service that runs what it builds; the folder
 * goes up once they are applied (model/upload.ts). */
export function UploadForm({ project }: { project: string }) {
  const t = useT()
  const navigate = useNavigate()
  const router = useRouter()
  const folder = useFolder()
  const [request] = useState(newRequest)
  const ready = folder.state.phase === "ready" ? folder.state : undefined
  const fields = useBuiltFields<UploadService>(project, newUploadService)
  const built = builtForm(fields, ready?.name.toLowerCase() ?? "", {
    dockerfile: ready ? ready.dockerfiles?.has(dockerfileAt(fields.form.directory, "")) : false,
  })
  const { name } = built
  const problems = uploadProblems(built.resolved, {
    taken: built.taken,
    badEnv: built.badEnv.length > 0,
    badBuildEnv: built.badBuildEnv.length > 0,
    hasFolder: !!ready,
  })
  const check = useCheck(Object.values(problems).some(Boolean))
  const place = (deployed: string) => serviceLink(project, { kind: "Deployment", name: deployed })
  // The live suggestion moves on (`site` → `site-2`) once the new service is listed.
  const planned = useRef(name)
  const deployment = useDeploy(
    project,
    () => void navigate(place(planned.current)),
    () => {
      if (ready)
        void startUpload({ project, build: planned.current, blob: ready.packed.blob, request, t })
    },
  )
  const ask = () => ({
    title: t("add.planUpload", name),
    changes: [createUploadService(built.resolved, request)],
    view: router.buildLocation(place(name)).href,
  })

  return (
    <CreateForm
      project={project}
      check={check}
      ask={ask}
      deployment={deployment}
      submit={() => {
        if (!check.check()) return
        planned.current = name
        void deployment.deploy(ask())
      }}
      action={t("action.deploy")}
      made={[
        { name, detail: t("deploy.fromUpload") },
        ...madeDomain(t, built.publicUrl ? built.host : "", built.domains),
      ]}
    >
      <FolderDrop folder={folder} missing={check.tried && !ready} />
      <ServiceNameField built={built} problems={problems} check={check} />
      <BuiltAsked built={built} problems={problems} check={check} source="upload" />
      <BuiltPublic built={built} problems={problems} check={check} />
      <BuiltMore built={built} problems={problems} check={check} source="upload" />
    </CreateForm>
  )
}
