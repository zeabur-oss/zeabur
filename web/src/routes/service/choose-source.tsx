import { useMutation, useQuery } from "@tanstack/react-query"
import { useState } from "react"
import { toast } from "sonner"

import { shownData, unreadWhy, type Schemas, type Problem as ProblemBody } from "@/api/client"
import { buildsQuery, projectChanged, projectPlanQuery } from "@/api/queries"
import { Ago } from "@/components/bits"
import { useGate } from "@/components/gate"
import { plannedObjects } from "@/components/plan/planned-objects"
import { Problem } from "@/components/problem"
import { SettingRow } from "@/components/setting-rows"
import { useT, type Translate } from "@/i18n"
import { listItems } from "@/lib/status"
import { applyPlan } from "@/model/apply"
import { branchOf, runsOf, type Build, type BuildChoice, type BuildRun } from "@/model/builds"
import type { Service } from "@/model/service"
import { phaseWord } from "@/routes/service/build-run"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogBody,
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
    build.gitUrl?.replace(/^https?:\/\//, "") ?? build.name,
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

export function ChooseSource({
  project,
  service,
  choice,
  rebuild = false,
}: Props & { rebuild?: boolean }) {
  const t = useT()
  const gate = useGate(project, "changeServices")
  const build = useGate(project, "build")
  const [open, setOpen] = useState(false)
  if (service.provenance.tool || !gate.open || (rebuild && !build.open)) return null
  return (
    <>
      <Button
        variant={rebuild ? "secondary" : "outline"}
        size={rebuild ? undefined : "sm"}
        onClick={() => setOpen(true)}
      >
        {t(rebuild ? "builds.rebuild" : choice.build ? "builds.changeChoice" : "builds.choose")}
      </Button>
      {open ? (
        <SourceDialog
          project={project}
          service={service}
          choice={choice}
          rebuild={rebuild}
          close={() => setOpen(false)}
        />
      ) : null}
    </>
  )
}

function details(t: Translate, build: Build, run: BuildRun | undefined, duplicate: boolean) {
  const at = run?.finishedAt ?? run?.startedAt ?? run?.createdAt
  const sep = t("common.sep")
  return (
    <span className="wrap-anywhere">
      {duplicate ? build.name + sep : null}
      {build.contextDir ? build.contextDir + sep : null}
      {phaseWord(t, run)}
      {at ? (
        <>
          {sep}
          <Ago iso={at} />
        </>
      ) : null}
      {duplicate ? null : sep + build.name}
    </span>
  )
}

function SourceDialog({
  project,
  service,
  choice,
  rebuild,
  close,
}: Props & { rebuild: boolean; close: () => void }) {
  const t = useT()
  const [selected, select] = useState("")
  const [yaml, showYaml] = useState(false)
  const query = useQuery(buildsQuery(project))
  const data = shownData(query)
  const builds = data?.builds.filter((b) => choice.candidates.includes(b.name)) ?? []
  const runs = listItems(data?.runs) ?? []
  const workload = { kind: service.kind, name: service.name }
  const changes: Schemas.Change[] = [
    { op: "chooseBuild", workload, container: choice.container, build: selected },
  ]
  if (rebuild) changes.push({ op: "rebuild", build: selected })
  const plan = useQuery({ ...projectPlanQuery(project, { changes }), enabled: !!selected })
  const error = unreadWhy(query) ?? unreadWhy(plan)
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
  const title = t(
    "builds.chooseTitle",
    service.containers.length > 1 ? choice.container : service.name,
  )
  return (
    <Dialog
      open
      onOpenChange={(next) => {
        if (!next && !save.isPending) close()
      }}
    >
      <DialogContent>
        <DialogHeader closeLabel={t("common.close")}>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>{t("builds.chooseHint", choice.candidates.length)}</DialogDescription>
        </DialogHeader>
        <DialogBody>
          {yaml && plan.data ? (
            plannedObjects(plan.data.objects)
          ) : (
            <RadioGroup
              aria-label={title}
              value={selected}
              disabled={save.isPending}
              onValueChange={(value) => {
                select(String(value))
                save.reset()
              }}
            >
              {builds.map((build) => {
                const text = label(t, build)
                const duplicate = builds.some((b) => b !== build && label(t, b) === text)
                return (
                  <RadioOption
                    key={build.name}
                    value={build.name}
                    label={<span className="wrap-anywhere">{text}</span>}
                    description={details(t, build, runsOf(runs, build)[0], duplicate)}
                  />
                )
              })}
            </RadioGroup>
          )}
          {error ? <Problem error={error} /> : null}
          {save.error ? <Problem problem={save.error} /> : null}
        </DialogBody>
        <DialogFooter>
          <Button
            variant="ghost"
            size="sm"
            className="mr-auto"
            disabled={!plan.data}
            onClick={() => showYaml(!yaml)}
          >
            {t(yaml ? "describe.describe" : "tab.yaml")}
          </Button>
          <Button
            size="sm"
            disabled={!plan.data || plan.isFetching || save.isPending}
            onClick={() => plan.data && save.mutate(plan.data)}
          >
            {t(rebuild ? "builds.useRebuild" : "builds.useSource")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
