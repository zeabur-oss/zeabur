import { useNavigate } from "@tanstack/react-router"
import { useState } from "react"
import PlusIcon from "~icons/ph/plus"

import type { Schemas } from "@/api/client"
import { FormField } from "@/components/form-field"
import { useDeploy } from "@/components/plan/deploy"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { DISPLAY_NAME_MAX, newProjectProblem, projectNameFrom } from "@/model/project"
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
import { Input } from "@zeabur-oss/design-system/components/input"

/** "New project", for those who may create namespaces. */
export function NewProjectButton({
  canCreate,
  taken,
}: {
  canCreate: Schemas.AccessReview | undefined
  taken: string[]
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  if (canCreate?.denied) return null
  return (
    <>
      <Button size="sm" data-testid="new-project" onClick={() => setOpen(true)}>
        <PlusIcon aria-hidden="true" data-icon="inline-start" />
        {t("projects.new")}
      </Button>
      {open ? <NewProjectDialog taken={taken} onClose={() => setOpen(false)} /> : null}
    </>
  )
}

/** What the person called the project, and its name in the cluster: made from the title until the
 * person writes one, and asked for when the title has nothing to make it of. */
function useProjectName(taken: string[]) {
  const [typed, setTyped] = useState("")
  const [written, setWritten] = useState<string>()
  // Namespaces the person cannot see, known once the server refused them.
  const [hidden, setHidden] = useState<string[]>([])
  const used = [...taken, ...hidden]
  const title = typed.trim()
  const made = projectNameFrom(title, used)
  const name = written?.trim() ?? made
  return {
    typed,
    setTyped,
    title,
    name,
    problem: newProjectProblem(name, used),
    tooLong: [...title].length > DISPLAY_NAME_MAX,
    asked: written !== undefined || (title !== "" && made === ""),
    written: written ?? "",
    write: setWritten,
    refused: written === undefined ? hidden.at(-1) : undefined,
    refuse: (one: string) => setHidden([...hidden, one]),
  }
}

type ProjectName = ReturnType<typeof useProjectName>

function NewProjectDialog({ taken, onClose }: { taken: string[]; onClose: () => void }) {
  const t = useT()
  const navigate = useNavigate()
  const project = useProjectName(taken)
  const { title, name, problem, tooLong } = project
  const [tried, setTried] = useState(false)
  const deployment = useDeploy(name, () => {
    onClose()
    void navigate({ to: "/projects/$project/create", params: { project: name } })
  })
  const { refusal } = deployment
  const nameUsed = refusal?.kind === "conflict" || refusal?.kind === "already-exists"
  const create = async () => {
    setTried(true)
    if (title === "" || problem || tooLong) return
    const refused = await deployment.deploy({
      title: t("projects.planNew", name),
      changes: [{ op: "createProject", displayName: title === name ? null : title }],
    })
    if (refused?.kind === "conflict" || refused?.kind === "already-exists") project.refuse(name)
  }
  return (
    <>
      <Dialog open onOpenChange={(next) => (next ? undefined : onClose())}>
        <DialogContent>
          <form
            className="contents"
            noValidate
            onSubmit={(event) => {
              event.preventDefault()
              void create()
            }}
          >
            <DialogHeader closeLabel={t("common.close")}>
              <DialogTitle>{t("projects.new")}</DialogTitle>
              <DialogDescription>{t("projects.newBody")}</DialogDescription>
            </DialogHeader>
            <DialogBody>
              <div className="flex flex-col gap-4">
                {refusal && !nameUsed ? <Problem problem={refusal} /> : null}
                <FormField
                  label={t("projects.newName")}
                  errors={[
                    tried && title === "" ? t("projects.problem.empty") : undefined,
                    tooLong ? t("projectSettings.tooLong", DISPLAY_NAME_MAX) : undefined,
                  ]}
                >
                  <Input
                    value={project.typed}
                    placeholder={t("projects.newNameExample")}
                    // oxlint-disable-next-line jsx-a11y/no-autofocus -- the dialog opens to type a name
                    autoFocus
                    autoComplete="off"
                    onChange={(event) => project.setTyped(event.target.value)}
                  />
                </FormField>
                <ClusterName project={project} tried={tried} />
              </div>
            </DialogBody>
            <DialogFooter>
              <Button type="button" variant="ghost" size="sm" onClick={onClose}>
                {t("edit.cancel")}
              </Button>
              <Button type="submit" size="sm" loading={deployment.deploying}>
                {t("projects.create")}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>
      {deployment.dialog}
    </>
  )
}

/** The name in the cluster: a line with a way to change it, or its own field. */
function ClusterName({ project, tried }: { project: ProjectName; tried: boolean }) {
  const t = useT()
  const { name, problem, refused, written, write } = project
  if (project.asked)
    return (
      <FormField
        label={t("projects.clusterName")}
        hint={t("projects.clusterNameHint")}
        errors={
          problem && (written || tried) ? [t(`projects.problem.${nameProblem(problem)}`)] : []
        }
      >
        <Input
          mono
          value={written}
          placeholder="online-shop"
          autoCapitalize="none"
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => write(event.target.value)}
        />
      </FormField>
    )
  if (name === "") return null
  return (
    <p className="text-xs text-secondary" role={refused ? "alert" : undefined}>
      {refused ? t("projects.nameUsed", refused) : null}
      {t("projects.clusterNameIs")}{" "}
      <span className="type-mono text-main wrap-anywhere" translate="no">
        {name}
      </span>
      {t("projects.clusterNameFixed")}{" "}
      <button
        type="button"
        className="font-medium text-main hover:underline"
        onClick={() => write(name)}
      >
        {t("projects.clusterNameChange")}
      </button>
    </p>
  )
}

const nameProblem = (problem: NonNullable<ReturnType<typeof newProjectProblem>>) =>
  problem === "empty" ? "noClusterName" : problem
