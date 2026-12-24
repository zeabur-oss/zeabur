// What a service is built from: its source, its newest image, and what is wrong with the source.
import { useMutation, useQuery } from "@tanstack/react-query"
import { useState } from "react"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import FolderSimpleIcon from "~icons/ph/folder-simple"
import GitBranchIcon from "~icons/ph/git-branch"
import RocketLaunchIcon from "~icons/ph/rocket-launch"
import UploadSimpleIcon from "~icons/ph/upload-simple"

import { isStatus, toProblem } from "@/api/client"
import { buildsQuery } from "@/api/queries"
import * as zeabur from "@/api/zeabur"
import { useGitRepository } from "@/components/add/git-repository"
import { CopyButton, More } from "@/components/bits"
import { FormField } from "@/components/form-field"
import { GateTip, useHereGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { incompleteBuilds } from "@/components/refused"
import { Entry, Fact, Facts, Section } from "@/components/section"
import { UploadFolderDrawer, UploadProgress } from "@/components/upload-folder"
import { listItems } from "@/lib/status"
import { useT } from "@/i18n"
import {
  buildErrors,
  branchOf,
  builtContainers,
  runsLatest,
  runsOf,
  sourceTrouble,
  shortSha,
  takesNewBuilds,
  type Build,
  type BuildRun,
  type Built,
} from "@/model/builds"
import { imageTag, isTask, type Service } from "@/model/service"
import type { ServicePlace } from "@/routes/search"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { Button } from "@zeabur-oss/design-system/components/button"
import { CopyInput } from "@zeabur-oss/design-system/components/copy-input"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

/** The service's builds, when a Zeabur Builder `Build` makes one of its images. */
export function useServiceBuilds(project: string, service: Service) {
  const query = useQuery({
    ...buildsQuery(project),
    refetchInterval: (query) => (query.state.data?.building ? 5_000 : 30_000),
  })
  const { error, isError } = query
  const data = isStatus(error, 401) || isStatus(error, 403) ? undefined : query.data
  const built = data ? builtContainers(service, data.builds) : []
  const errors = buildErrors(data)
  const runs = listItems(data?.runs) ?? []
  const stale = isError && !!data
  const incomplete = isError || incompleteBuilds(errors)
  return { builds: { data, runs, error, errors, stale, incomplete }, built }
}

/** Where one of the service's images is built from, and the actions on that build. */
export function SourceSection({
  project,
  service,
  built,
  runs: all,
  several,
  onTab,
}: {
  project: string
  service: Service
  built: Built
  runs: readonly BuildRun[]
  /** The service runs images of more than one Build. */
  several: boolean
  onTab: (place: ServicePlace) => void
}) {
  const t = useT()
  const gate = useHereGate("build")
  // Not part of the service draft, so its changes plan at once.
  const { plan, dialog } = usePlanner(project, undefined, true)
  const { build, container } = built
  const waiting = build.awaitingUpload && !build.latestImage
  const rebuild = () =>
    plan({ title: t("title.rebuild", build.name), changes: [{ op: "rebuild", build: build.name }] })
  return (
    <Section
      id={`build-${build.name}`}
      title={t("part.build")}
      count={several ? container : undefined}
      action={
        <span className="flex flex-wrap items-center gap-2">
          {build.archive ? (
            <UploadAction project={project} build={build.name} primary={waiting} />
          ) : null}
          {waiting ? null : (
            <GateTip gate={gate}>
              <Button variant="outline" size="sm" onClick={rebuild}>
                <ArrowClockwiseIcon aria-hidden="true" data-icon="inline-start" />
                {t("builds.rebuild")}
              </Button>
            </GateTip>
          )}
        </span>
      }
    >
      <SourceTrouble
        project={project}
        service={service}
        build={build}
        latest={runsOf(all, build)[0]}
        waiting={waiting}
      />
      <Facts>
        <SourceFact build={build} branch={branchOf(build)} />
        {build.latestImage ? (
          <Newest
            service={service}
            built={built}
            onDeploy={(image) =>
              void plan({
                title: t("title.deployBuild", service.name),
                changes: [
                  {
                    op: "image",
                    workload: { kind: service.kind, name: service.name },
                    container: several ? container : undefined,
                    image,
                  },
                ],
              })
            }
          />
        ) : null}
        {build.builder ? (
          <Fact label={t("builds.builder")}>
            <span className="truncate font-mono" translate="no">
              {build.builder}
            </span>
          </Fact>
        ) : null}
        {isTask(service.kind) ? null : (
          <Fact
            label={t("builds.auto")}
            action={<More onClick={() => onTab("build")}>{t("builds.settings")}</More>}
          >
            {t(takesNewBuilds(service) ? "builds.autoOn" : "builds.autoOff")}
          </Fact>
        )}
      </Facts>
      {dialog}
    </Section>
  )
}

/** The newest image, and deploying it while the service runs another. */
function Newest({
  service,
  built,
  onDeploy,
}: {
  service: Service
  built: Built
  onDeploy: (image: string) => void
}) {
  const t = useT()
  const gate = useHereGate("changeServices")
  const { build, image } = built
  const { latestImage } = build
  if (!latestImage) return null
  const current = runsLatest(image, build)
  const managed = service.provenance.tool
  const button = (
    <Button
      variant={current === false ? "default" : "outline"}
      size="sm"
      disabled={!!managed}
      onClick={() => onDeploy(latestImage)}
    >
      <RocketLaunchIcon aria-hidden="true" data-icon="inline-start" />
      {t("builds.deploy")}
    </Button>
  )
  return (
    <Fact
      label={t("builds.image")}
      action={
        current ? undefined : managed ? (
          <Tooltip content={t("builds.managedDeploy", managed)}>
            <span>{button}</span>
          </Tooltip>
        ) : (
          <GateTip gate={gate}>{button}</GateTip>
        )
      }
    >
      <span className="truncate font-mono" title={latestImage} translate="no">
        {imageTag(latestImage)}
      </span>
      <CopyButton value={latestImage} of={imageTag(latestImage)} />
      {current ? <Badge variant="ok">{t("releases.current")}</Badge> : null}
    </Fact>
  )
}

/** Why the source cannot be built now: no folder yet, a refused key, or what the Build says. */
function SourceTrouble({
  project,
  service,
  build,
  latest,
  waiting,
}: {
  project: string
  service: Service
  build: Build
  latest?: BuildRun
  waiting: boolean
}) {
  const t = useT()
  const progress = <UploadProgress project={project} build={build.name} />
  if (waiting)
    return (
      <Entry health="progress" title={t("builds.word.waitingUpload")}>
        <p className="text-secondary">{t("builds.waitingUpload", service.name)}</p>
        {progress}
      </Entry>
    )
  return (
    <>
      <NotBuildable project={project} build={build} latest={latest} />
      {build.suspended ? <Entry health="warn" title={t("builds.suspended")} /> : null}
      <div className="px-5 pb-4 empty:hidden">{progress}</div>
    </>
  )
}

/** The refused key and what the Build says about its source or its builder. */
function NotBuildable({
  project,
  build,
  latest,
}: {
  project: string
  build: Build
  latest?: BuildRun
}) {
  const t = useT()
  const trouble = sourceTrouble(build, latest)
  if (!trouble) return null
  const { as, refused, message } = trouble
  return (
    <Entry health={troubleTone[as]} title={t(troubleWord[as])}>
      {refused ? <Refused project={project} build={build} kind={refused} /> : null}
      {message ? (
        <p className="wrap-anywhere text-secondary" lang="en" translate="no">
          {message}
        </p>
      ) : null}
    </Entry>
  )
}

const troubleTone = {
  retrying: "progress",
  builderMissing: "fail",
  sourceFailed: "fail",
  notReady: "progress",
} as const

const troubleWord = {
  retrying: "builds.word.retrying",
  builderMissing: "builds.word.builderMissing",
  sourceFailed: "builds.word.sourceFailed",
  notReady: "builds.notReady",
} as const

/** Where the Git host takes a deploy key for the repository, when Zeabur knows. */
function DeployKeyPageLink({ url }: { url: string }) {
  const t = useT()
  const { repo } = useGitRepository(url)
  const page = repo?.deployKeyPage
  if (!repo || !page) return null
  return (
    <a
      href={page}
      target="_blank"
      rel="noreferrer"
      className="inline-flex items-center gap-1 self-start text-sm text-foreground hover:underline"
    >
      {t("add.deployKeyOpen", repo.host === "github.com" ? "GitHub" : "GitLab")}
      <ArrowSquareOutIcon aria-hidden="true" className="size-3.5" />
    </a>
  )
}

/** What to do when the Git host refuses the Build's credentials; for a deploy key, the key to add
 * again, read from its Secret only when asked. */
function Refused({
  project,
  build,
  kind,
}: {
  project: string
  build: Build
  kind: "deployKey" | "token"
}) {
  const t = useT()
  const show = useMutation({
    mutationFn: async () => await zeabur.revealDeployKey(project, build.name),
  })
  return (
    <div className="flex max-w-prose flex-col gap-2">
      <p>{t(`builds.rejected.${kind}`)}</p>
      {kind === "deployKey" ? (
        show.data ? (
          <FormField label={t("add.deployKeyPublic")}>
            <CopyInput value={show.data.publicKey} copyLabel={t("common.copy")} />
          </FormField>
        ) : (
          <Button
            variant="outline"
            size="sm"
            className="self-start"
            disabled={show.isPending}
            onClick={() => show.mutate()}
          >
            {t("builds.showKey")}
          </Button>
        )
      ) : null}
      {kind === "deployKey" ? <DeployKeyPageLink url={build.gitUrl ?? ""} /> : null}
      {show.isError ? (
        <Alert variant="destructive" role="alert">
          <AlertDescription>{toProblem(show.error).detail}</AlertDescription>
        </Alert>
      ) : null}
    </div>
  )
}

/** The button that uploads a folder or archive to a build, with its drawer. */
export function UploadAction({
  project,
  build,
  primary,
}: {
  project: string
  build: string
  primary: boolean
}) {
  const t = useT()
  const gate = useHereGate("build")
  const [uploading, setUploading] = useState(false)
  return (
    <>
      <GateTip gate={gate}>
        <Button
          variant={primary ? "default" : "outline"}
          size="sm"
          onClick={() => setUploading(true)}
        >
          <UploadSimpleIcon aria-hidden="true" data-icon="inline-start" />
          {t("builds.upload")}
        </Button>
      </GateTip>
      {uploading ? (
        <UploadFolderDrawer project={project} build={build} onClose={() => setUploading(false)} />
      ) : null}
    </>
  )
}

/** Where the build takes its source from: the uploaded folder or the Git repository. */
function SourceFact({ build, branch }: { build: Build; branch: string | undefined }) {
  const t = useT()
  if (build.archive)
    return (
      <Fact label={t("overview.source")}>
        <FolderSimpleIcon aria-hidden="true" />
        <span className="truncate">{t("builds.sourceUpload")}</span>
        {build.archiveDigest ? (
          <span className="truncate font-mono text-secondary" translate="no">
            {shortSha(build.archiveDigest)}
          </span>
        ) : null}
      </Fact>
    )
  if (!build.gitUrl) return null
  return (
    <Fact label={t("overview.source")}>
      <GitBranchIcon aria-hidden="true" />
      <span className="truncate font-mono" title={build.gitUrl} translate="no">
        {build.gitUrl.replace(/^https?:\/\//, "")}
        {branch ? `@${branch}` : ""}
      </span>
      {branch ? null : <span className="shrink-0 text-secondary">{t("builds.defaultBranch")}</span>}
    </Fact>
  )
}
