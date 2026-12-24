import type { ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { FormField } from "@/components/form-field"
import { useT } from "@/i18n"
import type { VolumeProblem, VolumeRow } from "@/model/volume-edit"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { Input } from "@zeabur-oss/design-system/components/input"

export type SetRow = (patch: Partial<VolumeRow>) => void

/** The message under a field, when `problem` is one of that field's. */
export function useProblems(problem: VolumeProblem | undefined) {
  const t = useT()
  return (...kinds: VolumeProblem[]) =>
    problem && kinds.includes(problem) ? [t(`storage.problem.${problem}`)] : []
}

/** The folder of the program that is on the disk. */
export function DiskPathField({
  row,
  hint,
  problem,
  set,
}: {
  row: VolumeRow
  hint?: string
  problem?: VolumeProblem
  set: SetRow
}) {
  const t = useT()
  const errors = useProblems(problem)("badPath", "pathTaken")
  return (
    <FormField
      label={t("storage.mountPath")}
      hint={errors.length > 0 ? undefined : hint}
      errors={errors}
    >
      <Input
        size="sm"
        mono
        placeholder="/data"
        value={row.mountPath}
        autoComplete="off"
        onChange={(event) => set({ mountPath: event.target.value })}
      />
    </FormField>
  )
}

export function Advanced({ children }: { children: ReactNode }) {
  const t = useT()
  return (
    <Collapsible>
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {t("form.advanced")}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className="flex flex-col gap-4 pt-2">{children}</div>
      </CollapsibleContent>
    </Collapsible>
  )
}
