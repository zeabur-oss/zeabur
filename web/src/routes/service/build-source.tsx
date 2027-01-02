import { useState, type ReactNode } from "react"
import FolderSimpleIcon from "~icons/ph/folder-simple"
import GitBranchIcon from "~icons/ph/git-branch"

import { useAfterRead } from "@/components/add/create-form"
import { Note, PathFields, type Shown } from "@/components/add/built-service"
import { FolderDrop, useFolder } from "@/components/add/folder-drop"
import {
  AccessFields,
  AddDeployKey,
  RepositoryFields,
  useDeployKeyReveal,
  useGitSource,
  type GitSourceState,
} from "@/components/add/git-source-fields"
import { MethodField, useAiMissing } from "@/components/add/method-field"
import { gitEntry, useGitChoice } from "@/components/add/menu"
import { useGitHubSource } from "@/components/add/repository-field"
import { FormField } from "@/components/form-field"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { usePlanStep } from "@/components/plan/planner"
import { SettingRow } from "@/components/setting-rows"
import { useT } from "@/i18n"
import { branchOf, createdRun, sourceContainer, type Build } from "@/model/builds"
import {
  gitSourceChange,
  gitSourceOf,
  withPathsOf,
  pathProblem,
  type BuildMethod,
  type GitSource,
} from "@/model/git-service"
import type { Service } from "@/model/service"
import { startUpload } from "@/model/upload"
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

const gitTitle = (build?: Build) => (build?.gitUrl ? "buildSource.changeGit" : "gitSource.open")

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
        {t(gitTitle(build))}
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

function useProblems(project: string, form: GitSource, git: GitSourceState) {
  return {
    ...git.problems,
    method: useAiMissing(project, form.method).blocked,
    directory: pathProblem(form.directory),
    dockerfile: pathProblem(form.dockerfile),
  }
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
  const problems = useProblems(project, form, git)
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
  const { run: review } = useAfterRead(read, (yaml) => {
    setTried(true)
    if (Object.values(problems).some(Boolean)) return
    step.plan({
      title: t("title.gitSource", service.name),
      yaml,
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
    title: t(gitTitle(build)),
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
    <PlanDrawer
      {...drawer}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={review}
          yaml
          disabled={problems.method}
          label={t("action.connectGit")}
        />
      }
    >
      <ReviewForm onReview={review}>
        <RepositoryFields git={git} shown={shown} />
        <MethodField
          project={project}
          value={form.method}
          onChange={(method) => set({ method: method as BuildMethod })}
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
  const [tried, setTried] = useState(false)
  const ready = folder.state.phase === "ready" ? folder.state : undefined
  const [chosen, setChosen] = useState<BuildMethod>()
  const method = chosen ?? folderMethod(build, (path) => ready?.dockerfiles?.has(path) ?? false)
  const aiMissing = useAiMissing(project, method).blocked
  const planner = usePlanStep(project, onClose, (plan) => {
    if (!ready) return
    const run = createdRun(plan)
    void startUpload({ project, build: service.name, blob: ready.packed.blob, run, t })
  })
  const review = (yaml?: boolean) => {
    setTried(true)
    if (!ready || aiMissing) return
    planner.plan({
      title: t("title.uploadSource", service.name),
      yaml,
      changes: [
        uploadSourceChange(build, {
          workload: { kind: service.kind, name: service.name },
          container: sourceContainer(service, build),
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
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={review}
          yaml
          disabled={aiMissing}
          label={t("action.upload")}
        />
      }
    >
      <ReviewForm onReview={review}>
        <FolderDrop folder={folder} missing={tried && !ready} />
        <MethodField
          project={project}
          value={method}
          onChange={(next) => setChosen(next as BuildMethod)}
          source="upload"
        />
        <Note>{t("upload.after")}</Note>
      </ReviewForm>
    </PlanDrawer>
  )
}
