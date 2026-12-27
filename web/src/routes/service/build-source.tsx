import { useState, type ReactNode } from "react"
import FolderSimpleIcon from "~icons/ph/folder-simple"
import GitBranchIcon from "~icons/ph/git-branch"

import { useAfterRead } from "@/components/add/create-form"
import { Note, PathFields, useOfferedMethods, type Shown } from "@/components/add/built-service"
import { FolderDrop, useFolder } from "@/components/add/folder-drop"
import {
  AccessFields,
  AddDeployKey,
  RepositoryFields,
  useDeployKeyReveal,
  useGitSource,
} from "@/components/add/git-source-fields"
import { gitEntry, useGitChoice } from "@/components/add/menu"
import { useGitHubSource } from "@/components/add/repository-field"
import { FormField } from "@/components/form-field"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { usePlanStep } from "@/components/plan/planner"
import { SettingRow } from "@/components/setting-rows"
import { useT } from "@/i18n"
import { branchOf, sourceContainer, type Build } from "@/model/builds"
import {
  gitSourceChange,
  gitSourceOf,
  withPathsOf,
  pathProblem,
  type BuildMethod,
  type GitSource,
} from "@/model/git-service"
import type { Service } from "@/model/service"
import { newRequest, startUpload } from "@/model/upload"
import { folderMethod, uploadSourceChange } from "@/model/upload-service"
import { RepositoryName, UploadAction } from "@/routes/service/builds"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Select } from "@zeabur-oss/design-system/components/select"

type Choice = "git" | "folder"

/** What the service's Build reads, a Git repository or a folder from this computer, changed with one
 * `setBuild`. An uploaded folder's Build keeps its upload action. */
export function BuildSource({
  project,
  service,
  build,
  secrets,
  alternative,
}: {
  project: string
  service: Service
  alternative?: ReactNode
  /** The Build named after the service, if any. */
  build?: Build
  secrets: boolean
}) {
  const t = useT()
  const choice = useGitChoice(project)
  const why = choice.gate.open && !choice.open ? gitEntry(choice, "git", t).why : undefined
  // Stays open after the apply turns the service into a Git one, to show its deploy key.
  const [open, setOpen] = useState<Choice>()
  const form = { project, service, build, onClose: () => setOpen(undefined) }
  return (
    <SettingRow
      label={t(build ? "buildSource.title" : "buildSource.fromSource")}
      hint={<SourceSummary build={build} why={why} />}
    >
      {alternative}
      <SourceActions project={project} build={build} disabled={!choice.open} onOpen={setOpen} />
      {open === "git" ? <Connect {...form} secrets={secrets} /> : null}
      {open === "folder" ? <UploadSource {...form} /> : null}
    </SettingRow>
  )
}

/** The row's sentence for each source. */
const sourceHint = (build: Build | undefined) =>
  build?.gitUrl ? "buildSource.git" : build?.archive ? "buildSource.upload" : "buildSource.image"

/** What the Build reads now: its repository and branch, and what a change does. */
function SourceSummary({ build, why }: { build?: Build; why?: string }) {
  const t = useT()
  const branch = build ? branchOf(build) : undefined
  return (
    <>
      {build?.gitUrl ? (
        <span
          className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1 type-mono text-main"
          translate="no"
        >
          <span className="truncate">
            <RepositoryName url={build.gitUrl} />
          </span>
          {branch ? (
            <span className="inline-flex min-w-0 items-center gap-1 wrap-anywhere">
              <GitBranchIcon aria-hidden="true" className="size-3.5" />
              {branch}
            </span>
          ) : null}
        </span>
      ) : null}
      <span className="block">{why || t(sourceHint(build))}</span>
    </>
  )
}

/** Git, and a folder: a new one for an uploaded folder's Build, else a switch to one. */
function SourceActions({
  project,
  build,
  disabled,
  onOpen,
}: {
  project: string
  build?: Build
  disabled: boolean
  onOpen: (choice: Choice) => void
}) {
  const t = useT()
  return (
    <div className="flex flex-wrap gap-2">
      <Button
        type="button"
        variant="outline"
        size="sm"
        disabled={disabled}
        onClick={() => onOpen("git")}
      >
        <GitBranchIcon aria-hidden="true" data-icon="inline-start" />
        {t(build?.gitUrl ? "buildSource.changeGit" : "gitSource.open")}
      </Button>
      {build?.archive ? (
        <UploadAction project={project} build={build.name} primary={false} />
      ) : (
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={disabled}
          onClick={() => onOpen("folder")}
        >
          <FolderSimpleIcon aria-hidden="true" data-icon="inline-start" />
          {t("builds.upload")}
        </Button>
      )}
    </div>
  )
}

/** Which container runs the build, when the service has several. */
function ContainerField({
  service,
  value,
  onChange,
}: {
  service: Service
  value: string
  onChange: (container: string) => void
}) {
  const t = useT()
  const main = service.containers.filter((c) => !c.init)
  if (main.length < 2) return null
  return (
    <FormField label={t("gitSource.container")}>
      <Select
        size="sm"
        value={value}
        onValueChange={(next) => onChange(next as string)}
        items={main.map((c) => ({ value: c.name, label: c.name }))}
      />
    </FormField>
  )
}

/** How the source is built: Railpack, its Dockerfile or the agent. */
function MethodSelect({
  project,
  value,
  onChange,
  source = "add",
}: {
  project: string
  value: BuildMethod
  onChange: (method: BuildMethod) => void
  /** `upload` says "folder" where `add` says "repository". */
  source?: "add" | "upload"
}) {
  const t = useT()
  const methods = useOfferedMethods(project, value)
  return (
    <FormField label={t("add.field.method")} hint={t(`${source}.methodHint.${value}`)}>
      <Select
        size="sm"
        value={value}
        onValueChange={(method) => onChange(method as BuildMethod)}
        items={methods.map((m) => ({ value: m, label: t(`add.method.${m}`) }))}
      />
    </FormField>
  )
}

/** The review of a source. With a deploy key the drawer stays open after the apply, to show the
 * key. */
function useKeyedStep(project: string, build: string, withKey: boolean, onClose: () => void) {
  const reveal = useDeployKeyReveal(project)
  const [phase, setPhase] = useState<"form" | "applying" | "applied">("form")
  const step = usePlanStep(
    project,
    () => (withKey ? setPhase("applying") : onClose()),
    () => {
      if (!withKey) return
      setPhase("applied")
      reveal.mutate(build)
    },
    () => setPhase("form"),
  )
  return { step, phase, reveal }
}

function Connect({
  project,
  service,
  build,
  secrets,
  onClose,
}: {
  project: string
  service: Service
  build?: Build
  secrets: boolean
  onClose: () => void
}) {
  const t = useT()
  const [current] = useState(() => gitSourceOf(build))
  const github = useGitHubSource(project, current.url)
  const [form, setForm] = useState<GitSource>(current)
  const set = (patch: Partial<GitSource>) => setForm((f) => ({ ...f, ...patch }))
  const git = useGitSource(github, form, set, secrets, current)
  const [tried, setTried] = useState(false)
  const shown: Shown = (problem, text) => (tried && problem ? [text()] : [])
  const [container, setContainer] = useState(sourceContainer(service, build) ?? "")
  const problems = {
    ...git.problems,
    directory: pathProblem(form.directory),
    dockerfile: pathProblem(form.dockerfile),
  }
  const { step, phase, reveal } = useKeyedStep(
    project,
    service.name,
    git.access === "deployKey",
    onClose,
  )
  const read = {
    pending: git.problems.url === "pending",
    typed: [form, container, ...github.typed],
  }
  const { run: review } = useAfterRead(read, () => {
    setTried(true)
    if (Object.values(problems).some(Boolean)) return
    step.plan({
      title: t("title.gitSource", service.name),
      changes: [
        gitSourceChange(
          withPathsOf({ ...form, ...git.resolved }, build),
          { kind: service.kind, name: service.name },
          container,
        ),
      ],
    })
  })

  const drawer = {
    step,
    onClose,
    title: t(build?.gitUrl ? "buildSource.changeGit" : "gitSource.open"),
    description: t("add.gitAfter"),
  }
  if (phase !== "form")
    return (
      <PlanDrawer
        {...drawer}
        footer={
          <div className="flex justify-end">
            <Button size="sm" onClick={onClose}>
              {t("gitSource.done")}
            </Button>
          </div>
        }
      >
        <AddDeployKey
          applying={phase === "applying"}
          reveal={reveal}
          host={git.keyHost}
          page={git.repo?.deployKeyPage ?? undefined}
        />
      </PlanDrawer>
    )
  return (
    <PlanDrawer {...drawer} footer={<ReviewFooter onCancel={onClose} onReview={review} />}>
      <ReviewForm onReview={review}>
        <RepositoryFields git={git} shown={shown} />
        <MethodSelect
          project={project}
          value={form.method}
          onChange={(method) => set({ method })}
        />
        {/* A Build's paths stay as its own options set them. */}
        {build ? null : (
          <PathFields
            form={form}
            onDirectory={(directory) => set({ directory })}
            onDockerfile={(dockerfile) => set({ dockerfile })}
            problems={problems}
            shown={shown}
          />
        )}
        <ContainerField service={service} value={container} onChange={setContainer} />
        <AccessFields
          git={git}
          shown={shown}
          tried={tried}
          savedToken={current.access === "token"}
        />
      </ReviewForm>
    </PlanDrawer>
  )
}

/** "Upload a folder" for a service that builds no folder: its Build reads the folder instead, or
 * a new one builds it, and the folder goes up once the plan is applied. */
function UploadSource({
  project,
  service,
  build,
  onClose,
}: {
  project: string
  service: Service
  build?: Build
  onClose: () => void
}) {
  const t = useT()
  const folder = useFolder()
  const [request] = useState(newRequest)
  const [tried, setTried] = useState(false)
  const ready = folder.state.phase === "ready" ? folder.state : undefined
  const [chosen, setChosen] = useState<BuildMethod>()
  const method = chosen ?? folderMethod(build, (path) => ready?.dockerfiles?.has(path) ?? false)
  const planner = usePlanStep(project, onClose, () => {
    if (ready)
      void startUpload({ project, build: service.name, blob: ready.packed.blob, request, t })
  })
  const review = () => {
    setTried(true)
    if (!ready) return
    planner.plan({
      title: t("title.uploadSource", service.name),
      changes: [
        uploadSourceChange(build, {
          workload: { kind: service.kind, name: service.name },
          container: sourceContainer(service, build),
          request,
          method,
        }),
      ],
    })
  }
  return (
    <PlanDrawer
      step={planner}
      onClose={onClose}
      title={t("builds.upload")}
      description={t("buildSource.uploadBody", service.name)}
      footer={<ReviewFooter onCancel={onClose} onReview={review} />}
    >
      <ReviewForm onReview={review}>
        <FolderDrop folder={folder} missing={tried && !ready} />
        <MethodSelect project={project} value={method} onChange={setChosen} source="upload" />
        <Note>{t("upload.after")}</Note>
      </ReviewForm>
    </PlanDrawer>
  )
}
