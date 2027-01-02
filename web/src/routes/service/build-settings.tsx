import { useQuery } from "@tanstack/react-query"
import { Fragment, useState } from "react"

import { creatableQuery } from "@/api/queries/objects"
import * as zeabur from "@/api/zeabur"
import { OutputDirField } from "@/components/add/built-service"
import { FormField } from "@/components/form-field"
import { useGate } from "@/components/gate"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { usePlanner, usePlanStep } from "@/components/plan/planner"
import { ReadOnlySettings, SettingButton, SettingRow, useReadOnly } from "@/components/setting-rows"
import { useT, type Translate } from "@/i18n"
import { cn } from "@/lib/utils"
import { buildChoices, reasonKey, sourceContainer, type Build } from "@/model/builds"
import {
  buildOptionsChange,
  buildOptionsOf,
  methodOf,
  otherVariables,
  outputDirIn,
  outputDirProblem,
  outputDirSecret,
  pathProblem,
  type BuildOptions,
} from "@/model/git-service"
import { imageOptions, envVariables, rightsOf } from "@/model/image-service"
import type { Service } from "@/model/service"
import { BuildSource } from "@/routes/service/build-source"
import { ChooseSource, SourceRow } from "@/routes/service/choose-source"
import { AutoDeploy } from "@/routes/service/auto-deploy"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

/** The source of the service's own Build, Git or a folder; the options and switches of each
 * `Build` that makes the service's images; stopping that Build. */
export function BuildRows({
  project,
  service,
  builds,
  keelWebhook,
}: {
  project: string
  service: Service
  builds: Build[]
  keelWebhook: string
}) {
  const gate = useGate(project, "build")
  const managed = useReadOnly()
  const secrets = imageOptions(rightsOf(useQuery(creatableQuery(project)).data)).secrets
  // `setBuild` writes the Build named after the service; a service built by another Build, by
  // several, or only for its init containers keeps its sources.
  const own = builds.find((b) => b.name === service.name)
  const choices = buildChoices(service)
  const editable = builds.length === 1 && own ? sourceContainer(service, own) : undefined
  const alternative = choices.find(
    (c) => c.container === editable && c.build === own?.name && gate.open,
  )
  const sourced =
    (!!editable && (choices.length === 0 || !!alternative)) ||
    (builds.length === 0 && choices.length === 0)
  const name = (build: Build) => (builds.length > 1 ? build.name : undefined)
  return (
    // A Build is its own object: the person may change it when another tool manages the service.
    <>
      {choices
        .filter((c) => c !== alternative)
        .map((choice) => (
          <SourceRow key={choice.container} project={project} service={service} choice={choice} />
        ))}
      <ReadOnlySettings value={!gate.open}>
        {sourced ? (
          <BuildSource
            project={project}
            service={service}
            build={own}
            secrets={secrets}
            alternative={
              alternative ? (
                <ChooseSource project={project} service={service} choice={alternative} />
              ) : null
            }
          />
        ) : null}
        {builds.map((build) => (
          <Fragment key={build.name}>
            <BuildOptionsRow project={project} build={build} name={name(build)} />
            <AutoDeploy
              service={service}
              build={build}
              name={name(build)}
              keelWebhook={keelWebhook}
              managed={managed || !gate.open}
            />
            {build.name === service.name ? (
              <StopBuilding project={project} service={service} />
            ) : null}
          </Fragment>
        ))}
      </ReadOnlySettings>
    </>
  )
}

/** "Stop building from source": the service's Build goes, the service keeps the image it runs. */
function StopBuilding({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const readOnly = useReadOnly()
  const planner = usePlanner(project, undefined, true)
  if (readOnly) return null
  return (
    <SettingRow label={t("stopBuilding.action")} hint={t("stopBuilding.hint")}>
      <Button
        type="button"
        variant="outline"
        size="sm"
        onClick={() =>
          planner.plan({
            title: t("title.stopBuilding", service.name),
            changes: [
              {
                op: "removeBuild",
                workload: { kind: service.kind, name: service.name },
              },
            ],
            notes: [
              t(
                buildChoices(service).length ? "stopBuilding.noteOthers" : "stopBuilding.note",
                service.name,
              ),
            ],
          })
        }
      >
        {t("stopBuilding.stop")}
      </Button>
      {planner.dialog}
    </SettingRow>
  )
}

function optionFacts(t: Translate, build: Build) {
  const variables = otherVariables(build).length
  return [
    t("buildOptions.directory", build.contextDir || "/"),
    build.dockerfile && t("buildOptions.dockerfile", build.dockerfile),
    variables < build.env.length && t("buildOptions.outputDir"),
    variables > 0 && t("buildOptions.variables", variables),
  ].filter(Boolean)
}

/** Where the Build looks in the source, and the variables only it reads. */
function BuildOptionsRow({
  project,
  build,
  name,
}: {
  project: string
  build: Build
  name?: string
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  return (
    <SettingRow
      label={t("buildOptions.title")}
      container={name}
      hint={
        <>
          {optionFacts(t, build).join(t("common.sep"))}
          {build.problem ? (
            <span className="line-clamp-3 wrap-anywhere text-fail-strong">
              {build.problem.reason === "ModelKeyMissing" ||
              build.problem.reason === "NamespaceNotAllowed"
                ? t(reasonKey(build.problem.reason))
                : (build.problem.message ?? build.problem.reason)}
            </span>
          ) : null}
        </>
      }
    >
      <SettingButton
        label={[t("common.edit"), t("buildOptions.title"), name].filter(Boolean).join(" ")}
        onClick={() => setOpen(true)}
      >
        {t("common.edit")}
      </SettingButton>
      {open ? (
        <BuildOptionsDrawer project={project} build={build} onClose={() => setOpen(false)} />
      ) : null}
    </SettingRow>
  )
}

/** The output folder that the Build has; `undefined` until its Secret is read. Only the folder is
 * kept, never the Secret's other values. */
function useSavedOutputDir(project: string, build: Build) {
  const at = outputDirSecret(build)
  const read = useQuery({
    queryKey: ["project", project, "outputDir", at],
    queryFn: async () => {
      if (!at) return ""
      const { values } = await zeabur.revealSecret(project, at.secret, { cache: "no-store" })
      return values[at.key]?.value ?? ""
    },
    enabled: !!at,
    staleTime: 0,
    gcTime: 0,
    retry: false,
  })
  return { value: at ? read.data : (build.outputDir ?? ""), unread: read.isError }
}

/** The output folder field of a Railpack build. Without the right to read its Secret there is no
 * field, and the variables list it. */
function useOutputDir(project: string, build: Build, added: BuildOptions["set"]) {
  const { value: was, unread } = useSavedOutputDir(project, build)
  const [typed, onChange] = useState<string>()
  const value = typed ?? outputDirIn(added) ?? was ?? ""
  const shown = methodOf(build) === "railpack" && !unread
  return {
    field: shown ? { value, onChange, disabled: was === undefined } : undefined,
    variables: shown ? otherVariables(build) : build.env,
    problem: shown ? outputDirProblem(typed) : undefined,
    change: { was, now: typed },
  }
}

function BuildOptionsDrawer({
  project,
  build,
  onClose,
}: {
  project: string
  build: Build
  onClose: () => void
}) {
  const t = useT()
  const [options, setOptions] = useState(() => buildOptionsOf(build))
  const [added, setAdded] = useState("")
  const [tried, setTried] = useState(false)
  const step = usePlanStep(project, onClose)
  const parsed = envVariables(added)
  const outputDir = useOutputDir(project, build, parsed.variables)
  const problems = {
    directory: pathProblem(options.directory),
    dockerfile: pathProblem(options.dockerfile),
    outputDir: outputDir.problem,
    env: parsed.bad.length > 0,
  }
  const change = buildOptionsChange(build, {
    ...options,
    set: parsed.variables,
    outputDir: outputDir.change,
  })
  const review = (yaml?: boolean) => {
    setTried(true)
    if (Object.values(problems).some(Boolean) || !change) return
    step.plan({ title: t("title.buildOptions", build.name), changes: [change], yaml })
  }
  const shown = (problem: unknown, text: string) => (tried && problem ? [text] : [])
  const path = (key: "directory" | "dockerfile", placeholder: string) => (
    <FormField
      label={t(`add.field.${key}`)}
      hint={t(`add.${key}Hint`)}
      errors={shown(problems[key], t(`add.problem.${key}`))}
    >
      <Input
        size="sm"
        mono
        value={options[key]}
        placeholder={placeholder}
        autoComplete="off"
        spellCheck={false}
        onChange={(event) => setOptions((o) => ({ ...o, [key]: event.target.value }))}
      />
    </FormField>
  )
  return (
    <PlanDrawer
      step={step}
      onClose={onClose}
      title={t("buildOptions.title")}
      description={t("buildOptions.hint")}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={review}
          yaml
          disabled={!change}
          label={t("action.save")}
        />
      }
    >
      <ReviewForm onReview={review}>
        {path("directory", "apps/web")}
        {build.builder === "dockerfile" || build.dockerfile
          ? path("dockerfile", "Dockerfile")
          : null}
        {outputDir.field ? (
          <OutputDirField
            {...outputDir.field}
            errors={shown(problems.outputDir, t("add.problem.outputDir"))}
          />
        ) : null}
        <BuildVariables
          variables={outputDir.variables}
          removed={options.removed}
          onRemoved={(removed) => setOptions((o) => ({ ...o, removed }))}
        />
        <FormField
          label={t("buildOptions.add")}
          hint={
            <>
              <span className="block">{t("buildOptions.addHint", build.envSecret)}</span>
              {build.builder === "dockerfile" ? (
                <span className="block">{t("add.buildVariablesDockerfile")}</span>
              ) : null}
            </>
          }
          errors={shown(problems.env, t("add.variablesBad", parsed.bad.join(", ")))}
        >
          <Textarea
            mono
            rows={3}
            value={added}
            placeholder="NPM_TOKEN=…"
            spellCheck={false}
            onChange={(event) => setAdded(event.target.value)}
          />
        </FormField>
      </ReviewForm>
    </PlanDrawer>
  )
}

function BuildVariables({
  variables,
  removed,
  onRemoved,
}: {
  variables: Build["env"]
  removed: readonly string[]
  onRemoved: (removed: string[]) => void
}) {
  const t = useT()
  const toggle = (name: string) =>
    onRemoved(removed.includes(name) ? removed.filter((n) => n !== name) : [...removed, name])
  return (
    <div className="flex flex-col gap-2">
      <h3 className="text-sm font-medium">{t("add.buildVariables")}</h3>
      {variables.length === 0 ? (
        <p className="type-meta text-muted-foreground">{t("buildOptions.none")}</p>
      ) : (
        <ul className="flex flex-col divide-y divide-v2-border rounded-lg border border-v2-border">
          {variables.map(({ name, secretName }) => (
            <li key={name} className="flex min-w-0 items-center gap-3 px-3 py-2">
              <div className="flex min-w-0 flex-1 flex-col">
                <span
                  className={cn(
                    "truncate font-mono text-sm",
                    removed.includes(name) && "text-muted-foreground line-through",
                  )}
                  translate="no"
                >
                  {name}
                </span>
                <span className="truncate type-meta text-muted-foreground">
                  {secretName
                    ? t("buildOptions.fromSecret", secretName)
                    : t("buildOptions.literal")}
                </span>
              </div>
              <Button type="button" variant="ghost" size="xs" onClick={() => toggle(name)}>
                {removed.includes(name) ? t("vars.undo") : t("buildOptions.remove")}
              </Button>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}
