import { useMutation, useQuery } from "@tanstack/react-query"
import { useState, type ComponentProps } from "react"
import { toast } from "sonner"

import { shownData, unreadWhy, type Schemas, type Problem as ProblemBody } from "@/api/client"
import { buildsQuery } from "@/api/queries/deployments"
import { projectChanged, projectPlanQuery } from "@/api/queries/projects"
import { buildReadHint } from "@/components/refused"
import { useGate } from "@/components/gate"
import { plannedObjects } from "@/components/plan/planned-objects"
import { Problem } from "@/components/problem"
import { SettingRow } from "@/components/setting-rows"
import { useI18n, useT, type Translate } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { listItems } from "@/lib/status"
import { applyPlan } from "@/model/apply"
import { buildErrors, branchOf, type Build, type BuildChoice, type BuildRun } from "@/model/builds"
import type { Service } from "@/model/service"
import { phaseWord } from "@/routes/service/build-run"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogBody,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

interface Props {
  project: string
  service: Service
  choice: BuildChoice
}

function label(t: Translate, build: Build) {
  if (build.archive) return t("builds.sourceUpload")
  return [
    build.gitUrl?.replace(/^https?:\/\/|\.git$/g, "") ?? build.name,
    branchOf(build) ?? t("builds.defaultBranch"),
  ].join(t("common.sep"))
}

export function SourceRow(props: Props) {
  const t = useT()
  const { project, service, choice } = props
  const data = shownData(useQuery(buildsQuery(project)))
  const current = data?.builds.find((b) => b.name === choice.build)
  const hint = current
    ? [label(t, current), current.name].join(t("common.sep"))
    : t("builds.several", choice.candidates.length)
  return (
    <SettingRow
      label={t("buildSource.title")}
      container={service.containers.length > 1 ? choice.container : undefined}
      hint={hint}
    >
      <ChooseSource {...props} />
    </SettingRow>
  )
}

export function ChooseSource({ project, service, choice }: Props) {
  const t = useT()
  const gate = useGate(project, "changeServices")
  const [open, setOpen] = useState(false)
  if (service.provenance.tool || !gate.open) return null
  return (
    <>
      <Button variant="outline" size="sm" onClick={() => setOpen(true)}>
        {t(choice.build ? "builds.changeChoice" : "builds.choose")}
      </Button>
      {open ? (
        <SourceDialog
          project={project}
          service={service}
          choice={choice}
          close={() => setOpen(false)}
        />
      ) : null}
    </>
  )
}

function LastRun({ run }: { run: BuildRun | undefined }) {
  const { t, locale } = useI18n()
  const at = [run?.finishedAt, run?.startedAt, run?.createdAt].find(Boolean)
  const ago = at ? formatAgo(at, locale) : undefined
  if (ago && run?.phase === "Succeeded") return t("builds.builtAgo", ago)
  return [phaseWord(t, run), ago].filter(Boolean).join(t("common.sep"))
}

/** The Builds to choose from. Two with the same repository and branch start with their names. */
function Sources({
  project,
  candidates,
  ...group
}: { project: string; candidates: string[] } & ComponentProps<typeof RadioGroup>) {
  const t = useT()
  const query = useQuery(buildsQuery(project))
  const data = shownData(query)
  const error = unreadWhy(query)
  if (!data) return error ? <Problem error={error} /> : null
  const runs = listItems(data.runs)
  const builds = data.builds.filter((b) => candidates.includes(b.name))
  return (
    <>
      {!runs ? (
        <p className="text-sm text-secondary">{buildReadHint(t, buildErrors(data))}</p>
      ) : null}
      <RadioGroup {...group}>
        {builds.map((build) => {
          const text = label(t, build)
          const duplicate = builds.some((b) => b !== build && label(t, b) === text)
          return (
            <RadioOption
              key={build.name}
              value={build.name}
              label={<span className="wrap-anywhere">{duplicate ? build.name : text}</span>}
              description={
                <span className="wrap-anywhere">
                  {(duplicate ? [text, build.contextDir] : [build.contextDir, build.name])
                    .filter(Boolean)
                    .join(t("common.sep"))}
                  {runs ? (
                    <>
                      <br />
                      {build.awaitingUpload ? (
                        t("builds.word.waitingUpload")
                      ) : (
                        <LastRun run={runs.find((r) => r.name === build.currentRun)} />
                      )}
                    </>
                  ) : null}
                </span>
              }
            />
          )
        })}
      </RadioGroup>
    </>
  )
}

/** The plan of the choice, made as soon as a Build is selected; the dialog is its review. */
function useChoice({ project, service, choice, rebuild, close }: DialogProps, selected: string) {
  const t = useT()
  const workload = { kind: service.kind, name: service.name }
  const changes: Schemas.Change[] = [
    { op: "chooseBuild", workload, container: choice.container, build: selected },
  ]
  if (rebuild) changes.push({ op: "rebuild", build: selected })
  const plan = useQuery({ ...projectPlanQuery(project, { changes }), enabled: !!selected })
  const save = useMutation<void, ProblemBody, Schemas.PlanResponse>({
    mutationFn: async (reviewed) => {
      const result = await applyPlan(project, changes, reviewed)
      if (result.end !== "done") throw result.problem
    },
    onSuccess: () => {
      void projectChanged(project)
      toast.success(t("toast.applied"))
      close()
    },
  })
  return { plan, save, ready: !plan.isFetching && !save.isPending ? plan.data : undefined }
}

type DialogProps = Props & { rebuild?: boolean; close: () => void }

export function SourceDialog(props: DialogProps) {
  const { project, service, choice, rebuild, close } = props
  const t = useT()
  const [selected, select] = useState("")
  const [yaml, showYaml] = useState(false)
  const { plan, save, ready } = useChoice(props, selected)
  const error = unreadWhy(plan)
  const title = t(
    "builds.chooseTitle",
    service.containers.length > 1 ? choice.container : service.name,
  )
  return (
    <Dialog open onOpenChange={(next) => !next && !save.isPending && close()}>
      <DialogContent variant="compact">
        <DialogHeader closeLabel={t("common.close")}>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>{t("builds.chooseHint", choice.candidates.length)}</DialogDescription>
        </DialogHeader>
        <DialogBody>
          {yaml && plan.data ? (
            plannedObjects(plan.data.objects)
          ) : (
            <Sources
              project={project}
              candidates={choice.candidates}
              aria-label={title}
              value={selected}
              disabled={save.isPending}
              onValueChange={(value) => {
                select(String(value))
                save.reset()
              }}
            />
          )}
          {error ? <Problem error={error} /> : null}
          {save.error ? <Problem problem={save.error} /> : null}
        </DialogBody>
        <DialogFooter className="flex-wrap">
          {plan.data ? (
            <Button variant="ghost" size="sm" className="mr-auto" onClick={() => showYaml(!yaml)}>
              {t(yaml ? "describe.describe" : "tab.yaml")}
            </Button>
          ) : null}
          <DialogClose render={<Button variant="ghost" size="sm" disabled={save.isPending} />}>
            {t("plan.cancel")}
          </DialogClose>
          <Button size="sm" disabled={!ready} onClick={() => ready && save.mutate(ready)}>
            {t(rebuild ? "builds.useRebuild" : "builds.useSource")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
