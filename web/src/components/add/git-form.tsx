import { useNavigate, useRouter } from "@tanstack/react-router"
import { useState } from "react"

import {
  BuiltAsked,
  type BuiltFormState,
  type BuiltProblems,
  BuiltMore,
  BuiltPublic,
  builtForm,
  ServiceNameField,
  useBuiltFields,
} from "@/components/add/built-service"
import { useCheck, type Check } from "@/components/add/check"
import { CreateForm, madeDomain } from "@/components/add/create-form"
import { FieldCard } from "@/components/add/deploy-layout"
import { useGitInspection } from "@/components/add/git-inspection"
import {
  AccessFields,
  AddDeployKey,
  RepositoryFields,
  useDeployKeyReveal,
  useGitSource,
  type DeployKeyReveal,
  type GitSourceState,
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

/** The service was made with a deploy key: the repository needs its public half to be built. */
function KeyToAdd({
  git,
  reveal,
  onOpen,
}: {
  git: ReturnType<typeof useGitSource>
  reveal: DeployKeyReveal
  onOpen: () => void
}) {
  const t = useT()
  return (
    <FieldCard>
      <AddDeployKey
        applying={false}
        reveal={reveal}
        host={git.keyHost}
        page={git.repo?.deployKeyPage ?? undefined}
      />
      <Button size="sm" className="self-start" onClick={onOpen}>
        {t("quickLook.open")}
      </Button>
    </FieldCard>
  )
}

const repositoryName = (git: GitSourceState) => git.repo?.path.split("/").at(-1) ?? ""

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
  const built = builtForm(fields, repositoryName(git), found)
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

  const [keyed, setKeyed] = useState<string>()
  const place = (service: string) => serviceLink(project, { kind: "Deployment", name: service })
  const reveal = useDeployKeyReveal(project)
  const deployment = useDeploy(project, () => {
    if (git.access !== "deployKey") return void navigate(place(name))
    setKeyed(name)
    reveal.mutate(name)
  })
  const ask = () => ({
    title: t("add.planGit", name),
    changes: createGitService(resolved),
    view: router.buildLocation(place(name)).href,
  })
  if (keyed)
    return <KeyToAdd git={git} reveal={reveal} onOpen={() => void navigate(place(keyed))} />

  return (
    <CreateForm
      choosesServers
      project={project}
      check={check}
      ask={ask}
      deployment={deployment}
      {...built.ai}
      read={{
        pending: git.problems.url === "pending" || reading,
        typed: [...fields.typed, ...github.typed],
      }}
      action={t("action.deploy")}
      made={[
        { name, detail: t("deploy.fromGit") },
        ...madeDomain(t, built.publicUrl ? built.host : "", built.domains),
      ]}
    >
      <GitFields git={git} unread={unread} built={built} problems={problems} check={check} />
    </CreateForm>
  )
}

function GitFields({
  git,
  unread,
  ...rest
}: {
  git: GitSourceState
  unread: boolean
  built: BuiltFormState
  problems: BuiltProblems & GitSourceState["problems"]
  check: Check
}) {
  const { problems, check } = rest
  // Zeabur asks how to read the repository once it could not read it by itself.
  const askAccess = unread && git.access !== "githubApp"
  const access = <AccessFields git={git} shown={check.shown} tried={check.tried} />
  return (
    <>
      <RepositoryFields git={git} shown={check.shown} />
      {askAccess ? access : null}
      <ServiceNameField {...rest} />
      <BuiltAsked {...rest} source="git" unread={unread} />
      <BuiltPublic {...rest} />
      <BuiltMore
        {...rest}
        source="git"
        access={askAccess ? undefined : access}
        refused={!askAccess && !!(problems.hostKeys || problems.token)}
      />
    </>
  )
}
