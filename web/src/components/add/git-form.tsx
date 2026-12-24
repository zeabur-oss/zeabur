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
import { CreateForm, madeDomain, useAfterRead } from "@/components/add/create-form"
import { FieldCard } from "@/components/add/deploy-layout"
import { useGitInspection } from "@/components/add/git-inspection"
import {
  AccessFields,
  AddDeployKey,
  RepositoryFields,
  useDeployKeyReveal,
  useGitSource,
} from "@/components/add/git-source-fields"
import { useGitHubSource } from "@/components/add/repository-field"
import { useDeploy } from "@/components/plan/deploy"
import { useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import {
  builtProblems,
  createGitService,
  newGitService,
  type GitService,
} from "@/model/git-service"
import { Button } from "@zeabur-oss/design-system/components/button"

/** "Deploy from Git": Zeabur Builder's Build, the service that runs what it builds, and the
 * repository's credentials. `start` is the repository's address to begin with. */
export function GitForm({ project, start }: { project: string; start: string }) {
  const t = useT()
  const navigate = useNavigate()
  const router = useRouter()
  const github = useGitHubSource(project, start)
  const fields = useBuiltFields<GitService>(project, () => ({ ...newGitService(), url: start }))
  const git = useGitSource(github, fields.form, fields.set, fields.options.secrets)
  const { reading, unread, found } = useGitInspection(git)
  const built = builtForm(fields, git.repo?.path.split("/").at(-1) ?? "", found)
  const { name } = built

  const resolved: GitService = { ...built.resolved, ...git.resolved }
  const problems = {
    ...builtProblems(resolved, {
      taken: built.taken,
      badEnv: built.badEnv.length > 0,
      badBuildEnv: built.badBuildEnv.length > 0,
    }),
    ...git.problems,
  }
  const check = useCheck(reading || Object.values(problems).some(Boolean))

  // The live suggestion moves on (`site` → `site-2`) once the new service is listed.
  const planned = useRef(name)
  const [keyed, setKeyed] = useState<string>()
  const service = (deployed: string) => serviceLink(project, { kind: "Deployment", name: deployed })
  const reveal = useDeployKeyReveal(project)
  const deployment = useDeploy(project, () => {
    if (git.access !== "deployKey") return void navigate(service(planned.current))
    setKeyed(planned.current)
    reveal.mutate(planned.current)
  })
  const ask = () => ({
    title: t("add.planGit", name),
    changes: createGitService(resolved),
    view: router.buildLocation(service(name)).href,
  })
  const { run: submit, waiting } = useAfterRead(git.problems.url === "pending" || reading, () => {
    if (!check.check()) return
    planned.current = name
    void deployment.deploy(ask())
  })

  if (keyed)
    return (
      <FieldCard>
        <AddDeployKey
          applying={false}
          reveal={reveal}
          host={git.keyHost}
          page={git.repo?.deployKeyPage ?? undefined}
        />
        <Button size="sm" className="self-start" onClick={() => void navigate(service(keyed))}>
          {t("quickLook.open")}
        </Button>
      </FieldCard>
    )

  // Zeabur asks how to read the repository once it could not read it by itself.
  const askAccess = unread || git.access === "githubApp"
  const access = <AccessFields git={git} shown={check.shown} tried={check.tried} />
  return (
    <CreateForm
      project={project}
      check={check}
      ask={ask}
      deployment={deployment}
      submit={submit}
      waiting={waiting}
      action={t("action.deploy")}
      made={[
        { name, detail: t("deploy.fromGit") },
        ...madeDomain(t, built.publicUrl ? built.host : "", built.domains),
      ]}
    >
      <RepositoryFields git={git} shown={check.shown} />
      {askAccess ? access : null}
      <ServiceNameField built={built} problems={problems} check={check} />
      <BuiltAsked built={built} problems={problems} check={check} source="git" unread={unread} />
      <BuiltPublic built={built} problems={problems} check={check} />
      <BuiltMore
        built={built}
        problems={problems}
        check={check}
        source="git"
        access={askAccess ? undefined : access}
        refused={!askAccess && (problems.hostKeys || problems.token)}
      />
    </CreateForm>
  )
}
