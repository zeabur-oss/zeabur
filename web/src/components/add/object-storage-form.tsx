import { useQuery } from "@tanstack/react-query"
import { useNavigate, useRouter } from "@tanstack/react-router"
import { useState } from "react"

import { templatesQuery } from "@/api/queries/create"
import { StoreFields } from "@/components/add/store-fields"
import { TemplateProblem, useTemplateProblem } from "@/components/add/template-problem"
import { useStoreNames } from "@/components/add/taken"
import { useCheck } from "@/components/add/check"
import { CreateForm } from "@/components/add/create-form"
import { useNewConnections } from "@/components/connect"
import { NameField } from "@/components/form-field"
import { useDeploy } from "@/components/plan/deploy"
import type { PlanAsk } from "@/components/plan/planner"
import { StorageClassField, StorageSizeField, useStorage } from "@/components/storage-class"
import { useT } from "@/i18n"
import { parseQuantity } from "@/lib/amount"
import { objectStorageLink } from "@/lib/place"
import { useQuantityFormat } from "@/lib/quantity"
import { useTyped } from "@/lib/typed"
import { nameProblem } from "@/model/database-create"
import { placeOf, survivesOne } from "@/model/disk"
import { nameFromImage } from "@/model/image-service"
import { bucketProblem, newObjectStorage, pendingObjectStorage } from "@/model/object-storage"
import { chosenClass, classNamed, lacksClass } from "@/model/storage"

/** The form of a new object store and what is wrong with it. */
function useNewObjectStorage(project: string) {
  const taken = useStoreNames(project)
  const templates = useQuery(templatesQuery).data?.items ?? []
  const offered = newObjectStorage(templates)
  const [typed, set] = useTyped({ ...offered, name: nameFromImage(offered.name, taken) })
  const [bucket, setBucket] = useState("uploads")
  const form = { ...typed, storage: typed.storage.trim(), buckets: bucket ? [bucket] : [] }
  const problems = {
    name: nameProblem(form.name, taken),
    bucket: bucket ? bucketProblem(bucket, []) : undefined,
    storage: parseQuantity(form.storage) === undefined,
  }
  return { form, set, bucket, setBucket, problems, templates }
}

/** A new object store, with its first bucket and the services that will use it. */
export function ObjectStorageForm({ project }: { project: string }) {
  const t = useT()
  const navigate = useNavigate()
  const router = useRouter()
  const { exact } = useQuantityFormat()
  const { form, set, bucket, setBucket, problems, templates } = useNewObjectStorage(project)
  const templateProblem = useTemplateProblem("objectStorage", templates)
  const storage = useStorage(project)
  const noClass = lacksClass(storage, form.storageClass)
  const copied = survivesOne(placeOf([], classNamed(storage, form.storageClass)))
  const connections = useNewConnections(project, pendingObjectStorage(form, project))
  const check = useCheck(Object.values(problems).some(Boolean) || !!connections.problem || noClass)
  const deployment = useDeploy(project, () => void navigate(objectStorageLink(project, form)))
  const ask = (): PlanAsk => ({
    title: t("s3.planCreate", form.name),
    changes: [{ op: "createObjectStorage", ...form }, ...connections.changes()],
    notes: connections.notes(),
    view: router.buildLocation(objectStorageLink(project, form)).href,
  })
  return (
    <CreateForm
      project={project}
      check={check}
      ask={ask}
      deployment={deployment}
      blocked={!!templateProblem}
      action={t("create.button")}
      made={[
        { name: form.name, detail: t("deploy.storageOf", exact(form.storage, "bytes")) },
        ...(bucket ? [{ name: bucket, detail: t("s3.field.bucket") }] : []),
      ]}
      notes={copied ? [] : [t("s3.oneCopy")]}
    >
      <TemplateProblem problem={templateProblem} name="SeaweedFS" />
      <div className="grid grid-cols-1 gap-5 sm:grid-cols-2">
        <StorageSizeField
          label={t("deploy.size")}
          storage={storage}
          storageClass={form.storageClass}
          value={form.storage}
          bad={check.tried && problems.storage}
          onChange={(value) => set({ storage: value })}
        />
        <NameField
          label={t("s3.field.bucket")}
          hint={t("s3.bucketHint")}
          error={
            check.shown(problems.bucket, () => t(`s3.bucket.${problems.bucket ?? "empty"}`))[0]
          }
          value={bucket}
          onChange={setBucket}
        />
      </div>
      <StoreFields
        name={form.name}
        nameError={check.shown(problems.name, () => t(`s3.name.${problems.name ?? "empty"}`))[0]}
        onName={(name) => set({ name })}
        connections={connections}
        check={check}
        settingsRefused={noClass}
      >
        <StorageClassField
          storage={storage}
          value={form.storageClass}
          onChange={(name) => set({ storageClass: chosenClass(storage, name) })}
          errors={check.shown(noClass, () => t("storage.problem.noClass"))}
        />
      </StoreFields>
    </CreateForm>
  )
}
