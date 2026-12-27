// What a service is built from: its source, its newest image, and what is wrong with the source.
import { useMutation, useQuery } from "@tanstack/react-query"
import { useState } from "react"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import RocketLaunchIcon from "~icons/ph/rocket-launch"
import UploadSimpleIcon from "~icons/ph/upload-simple"

import { isUnread, shownData, toProblem, unreadWhy } from "@/api/client"
import { buildsQuery } from "@/api/queries"
import * as zeabur from "@/api/zeabur"
import { useGitRepository } from "@/components/add/git-repository"
import { CopyButton } from "@/components/bits"
import { CopyField } from "@/components/copy-field"
import { FormField } from "@/components/form-field"
import { GateTip, useHereGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { incompleteBuilds } from "@/components/refused"
import { StatusDot } from "@/components/status"
import { UploadFolderDrawer, UploadProgress } from "@/components/upload-folder"
import { useT, type Translate } from "@/i18n"
import { listItems } from "@/lib/status"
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
import { Row } from "@/routes/service/deployment-row"

import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card, CardBody } from "@zeabur-oss/design-system/components/card"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

/** The service's builds, when a Zeabur Builder `Build` makes one of its images. */
export function useServiceBuilds(project: string, service: Service) {
  const query = useQuery(buildsQuery(project))
  const data = shownData(query)
  const built = data ? builtContainers(service, data.builds) : []
  const names = new Set(
    Object.values(service.buildSources ?? {}).flatMap((source) => source.candidates),
  )
  const candidates = data?.builds.filter((build) => names.has(build.name)) ?? []
  const errors = buildErrors(data)
  const runs = listItems(data?.runs) ?? []
  const incomplete = isUnread(query) || incompleteBuilds(errors)
  return { builds: { data, runs, candidates, error: unreadWhy(query), errors, incomplete }, built }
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
  /** The service has more than one container. */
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
  const { branch, title, digest } = sourceOf(t, build)
  return (
    <section aria-label={several ? `${t("part.build")} ${container}` : t("part.build")}>
      <Card title={several ? <h3 translate="no">{container}</h3> : undefined}>
        <SourceTrouble
          project={project}
          service={service}
          build={build}
          latest={runsOf(all, build)[0]}
          waiting={waiting}
        />
        <Row
          title={title}
          facts={[
            branch,
            digest,
            isTask(service.kind)
              ? null
              : t(takesNewBuilds(service) ? "builds.autoOn" : "builds.autoOff"),
            build.builder ? `${t("builds.builder")} ${build.builder}` : null,
          ]}
          actions={
            <span className="flex flex-wrap items-center justify-end gap-1">
              {isTask(service.kind) ? null : (
                <Button variant="ghost" onClick={() => onTab("build")}>
                  {t("builds.settings")}
                </Button>
              )}
              {build.archive ? (
                <UploadAction project={project} build={build.name} primary={waiting} />
              ) : null}
              {waiting ? null : (
                <GateTip gate={gate}>
                  <Button variant="secondary" onClick={rebuild}>
                    {t("builds.rebuild")}
                  </Button>
                </GateTip>
              )}
            </span>
          }
        />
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
      </Card>
      {dialog}
    </section>
  )
}

export function RepositoryName({ url }: { url: string }) {
  return (
    <span className="type-mono" title={url} translate="no">
      {url.replace(/^https?:\/\//, "")}
    </span>
  )
}

/** The repository or the uploaded folder, and the branch or the digest of what was built. */
function sourceOf(t: Translate, build: Build) {
  if (build.archive)
    return { title: t("builds.sourceUpload"), digest: shortSha(build.archiveDigest) }
  const branch = branchOf(build)
  return {
    title: build.gitUrl ? (
      <RepositoryName url={build.gitUrl} />
    ) : (
      <span className="type-mono" translate="no">
        {build.name}
      </span>
    ),
    branch: branch ? t("builds.onBranch", branch) : t("builds.defaultBranch"),
  }
}

/** The newest image while the service runs another, and deploying it. */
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
  const current = runsLatest(image, build)
  if (!latestImage || current) return null
  const managed = service.provenance.tool
  const button = (
    <Button
      variant={current === false ? "default" : "secondary"}
      disabled={!!managed}
      onClick={() => onDeploy(latestImage)}
    >
      <RocketLaunchIcon aria-hidden="true" data-icon="inline-start" />
      {t("builds.deploy")}
    </Button>
  )
  return (
    <Row
      health={current === false ? "warn" : undefined}
      title={
        <>
          <span className="type-mono" title={latestImage} translate="no">
            {imageTag(latestImage)}
          </span>
          <CopyButton value={latestImage} of={imageTag(latestImage)} />
        </>
      }
      facts={[t("builds.image")]}
      actions={
        built.init ? null : managed ? (
          <Tooltip content={t("builds.managedDeploy", managed)}>
            <span>{button}</span>
          </Tooltip>
        ) : (
          <GateTip gate={gate}>{button}</GateTip>
        )
      }
    />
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
      <ListRow
        as="div"
        leading={<StatusDot health="progress" />}
        title={t("builds.word.waitingUpload")}
        description={
          <>
            <p className="text-secondary">{t("builds.waitingUpload", service.name)}</p>
            {progress}
          </>
        }
      />
    )
  return (
    <>
      <NotBuildable project={project} build={build} latest={latest} />
      {build.suspended ? (
        <ListRow as="div" leading={<StatusDot health="warn" />} title={t("builds.suspended")} />
      ) : null}
      <CardBody className="empty:hidden">{progress}</CardBody>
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
    <ListRow
      as="div"
      leading={<StatusDot health={troubleTone[as]} />}
      title={t(troubleWord[as])}
      description={
        <>
          {refused ? <Refused project={project} build={build} kind={refused} /> : null}
          {message ? (
            <p className="wrap-anywhere text-secondary" lang="en" translate="no">
              {message}
            </p>
          ) : null}
        </>
      }
    />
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
      className={buttonVariants({ variant: "ghost", className: "-ms-3 self-start" })}
    >
      {t("add.deployKeyOpen", repo.host === "github.com" ? "GitHub" : "GitLab")}
      <ArrowSquareOutIcon aria-hidden="true" />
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
            <CopyField value={show.data.publicKey} label={t("common.copy")} />
          </FormField>
        ) : (
          <Button
            variant="secondary"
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
        <Button variant={primary ? "default" : "secondary"} onClick={() => setUploading(true)}>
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
