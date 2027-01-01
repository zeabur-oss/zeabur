// What a service is built from: its source, its newest image, and what is wrong with the source.
import { useMutation, useQuery } from "@tanstack/react-query"
import { useState } from "react"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import DotsThreeIcon from "~icons/ph/dots-three"
import RocketLaunchIcon from "~icons/ph/rocket-launch"
import UploadSimpleIcon from "~icons/ph/upload-simple"

import { isUnread, shownData, toProblem, unreadWhy } from "@/api/client"
import { buildsQuery } from "@/api/queries/deployments"
import * as zeabur from "@/api/zeabur"
import { CopyField } from "@/components/copy-field"
import { useGitRepository } from "@/components/add/git-repository"
import { CopyButton } from "@/components/bits"
import { BuildsNotAllowed } from "@/components/builds-not-allowed"
import { FormField } from "@/components/form-field"
import { GatedMenuItem, GateTip, useHereGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { incompleteBuilds } from "@/components/refused"
import { Entry } from "@/components/section"
import { UploadFolderDrawer, UploadProgress } from "@/components/upload-folder"
import { listItems } from "@/lib/status"
import { useT, type Translate } from "@/i18n"
import {
  buildErrors,
  branchOf,
  builtContainers,
  runsLatest,
  sourceTrouble,
  uploadBlocked,
  shortSha,
  takesNewBuilds,
  type Build,
  type Built,
} from "@/model/builds"
import { imageTag, isTask, type Service } from "@/model/service"
import type { ServicePlace } from "@/lib/page-places"
import { Row } from "@/components/deployment-row"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { buildMethods } from "@/model/git-service"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Menu, MenuContent, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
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
  const chosen = built.map(({ build }) => build.name)
  const first = service.containers.find((c) => service.buildSources?.[c.name])?.name
  const primary = built.find((b) => b.container === first)?.build
  return {
    first,
    source: first && service.buildSources?.[first]?.build,
    primary,
    builds: { data, runs, candidates, chosen, error: unreadWhy(query), errors, incomplete },
    built,
  }
}

/** Where one of the service's images is built from, and the actions on that build. */
export function SourceSection({
  project,
  service,
  built,
  several,
  onTab,
}: {
  project: string
  service: Service
  built: Built
  /** The service has more than one container. */
  several: boolean
  onTab: (place: ServicePlace) => void
}) {
  const t = useT()
  const gate = useHereGate("build")
  // Not part of the service draft, so its changes plan at once.
  const { plan, dialog } = usePlanner(project, undefined, true)
  const { build, container } = built
  const waiting = build.awaitingUpload && !uploadBlocked(build)
  const rebuild = (cachePolicy?: "Ignore") =>
    void plan({
      title: t("title.rebuild", build.name),
      changes: [{ op: "rebuild", build: build.name, cachePolicy }],
      notes: cachePolicy && build.builder === "agent" ? [t("builds.newDockerfile")] : undefined,
    })
  const { branch, title, digest } = sourceOf(t, build)
  return (
    <section aria-label={several ? `${t("part.build")} ${container}` : t("part.build")}>
      <Card variant="list">
        <SourceTrouble project={project} service={service} build={build} waiting={waiting} />
        <Row
          stackActions
          title={title}
          facts={[
            several ? container : null,
            branch,
            digest,
            isTask(service.kind)
              ? null
              : t(takesNewBuilds(service) ? "builds.autoOn" : "builds.autoOff"),
            builtBy(t, build.builder),
          ]}
          actions={
            <span className="flex flex-wrap items-center justify-end gap-1">
              {isTask(service.kind) ? null : (
                <Button variant="ghost" size="sm" onClick={() => onTab("build")}>
                  {t("builds.settings")}
                </Button>
              )}
              {build.archive ? (
                <UploadAction project={project} build={build.name} primary={waiting} />
              ) : null}
              {waiting ? null : (
                <>
                  <GateTip gate={gate}>
                    <Button variant="secondary" size="sm" onClick={() => rebuild()}>
                      {t("builds.rebuild")}
                    </Button>
                  </GateTip>
                  <Menu>
                    <MenuTrigger
                      render={
                        <Button
                          variant="ghost"
                          size="icon-sm"
                          aria-label={t("builds.moreActions")}
                        />
                      }
                    >
                      <DotsThreeIcon aria-hidden="true" />
                    </MenuTrigger>
                    <MenuContent align="end">
                      <GatedMenuItem gate={gate} onClick={() => rebuild("Ignore")}>
                        {t("builds.rebuildNoCache")}
                      </GatedMenuItem>
                    </MenuContent>
                  </Menu>
                </>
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

/** How the source is built; a builder of the cluster's own keeps its name. */
function builtBy(t: Translate, builder: string | null | undefined) {
  if (!builder) return null
  if (builder === "agent") return t("builds.builtByAi")
  const method = buildMethods.find((m) => m === builder)
  return t("builds.builtWith", method ? t(`add.method.${method}`) : builder)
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
      size="sm"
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
  waiting,
}: {
  project: string
  service: Service
  build: Build
  waiting: boolean
}) {
  const t = useT()
  const progress = <UploadProgress project={project} build={build.name} />
  if (waiting)
    return (
      <>
        <NotBuildable project={project} build={build} />
        <Entry health="progress" title={t("builds.word.waitingUpload")}>
          <p className="text-secondary">{t("builds.waitingUpload", service.name)}</p>
          {progress}
        </Entry>
      </>
    )
  return (
    <>
      {build.problem?.condition !== "BuildRun" ? (
        <NotBuildable project={project} build={build} />
      ) : null}
      {build.suspended ? <Entry health="warn" title={t("builds.suspended")} /> : null}
      <div className="px-5 pb-4 empty:hidden">{progress}</div>
    </>
  )
}

/** The refused key and what the Build says about its source or its builder. */
function NotBuildable({ project, build }: { project: string; build: Build }) {
  const t = useT()
  const trouble = sourceTrouble(build)
  if (!trouble) return null
  const { as, refused, message } = trouble
  return (
    <Entry health={troubleTone[as]} title={t(troubleWord[as])}>
      {refused ? <Refused project={project} build={build} kind={refused} /> : null}
      {as === "notAllowed" ? <BuildsNotAllowed /> : null}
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
  notAllowed: "fail",
  sourceFailed: "fail",
  notReady: "progress",
} as const

const troubleWord = {
  retrying: "builds.word.retrying",
  builderMissing: "builds.word.builderMissing",
  notAllowed: "builds.word.notAllowed",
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
            <CopyField value={show.data.publicKey} label={t("common.copy")} />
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
