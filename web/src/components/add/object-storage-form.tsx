import { useQuery } from "@tanstack/react-query"
import { useNavigate, useRouter } from "@tanstack/react-router"
import { useRef, useState } from "react"

import { templatesQuery } from "@/api/queries"
import { useCheck } from "@/components/add/check"
import { CreateForm, More } from "@/components/add/create-form"
import { ConnectionVariables, UsedBy, useNewConnections } from "@/components/connect"
import { NameField } from "@/components/form-field"
import { useObjectStorage } from "@/components/object-storage"
import { useDeploy } from "@/components/plan/deploy"
import { StorageClassField, StorageSizeField, useStorage } from "@/components/storage-class"
import { useT } from "@/i18n"
import { parseQuantity } from "@/lib/amount"
import { objectStorageLink } from "@/lib/place"
import { useQuantityFormat } from "@/lib/quantity"
import { useTyped } from "@/lib/typed"
import { nameProblem } from "@/model/databases"
import { nameFromImage } from "@/model/image-service"
import {
  bucketProblem,
  createObjectStorage,
  newObjectStorage,
  pendingObjectStorage,
} from "@/model/object-storage"
import { chosenClass } from "@/model/storage"

/** A new object store, with its first bucket and the services that will use it. */
export function ObjectStorageForm({ project }: { project: string }) {
  const t = useT()
  const navigate = useNavigate()
  const router = useRouter()
  const { exact } = useQuantityFormat()
  const taken = useObjectStorage(project).data?.items.map((s) => s.name) ?? []
  const offered = newObjectStorage(useQuery(templatesQuery).data?.items)
  const [form, set] = useTyped({ ...offered, name: nameFromImage(offered.name, taken) })
  const [bucket, setBucket] = useState("uploads")
  const storage = useStorage(project)
  const full = { ...form, storage: form.storage.trim(), buckets: bucket ? [bucket] : [] }
  const connections = useNewConnections(project, pendingObjectStorage(full, project))
  const nameIssue = nameProblem(form.name, taken)
  const bucketIssue = bucket ? bucketProblem(bucket, []) : undefined
  const storageBad = parseQuantity(full.storage) === undefined
  const check = useCheck(!!(nameIssue || bucketIssue || storageBad || connections.problem))
  const planned = useRef(form)
  const deployment = useDeploy(
    project,
    () => void navigate(objectStorageLink(project, planned.current)),
  )
  const ask = () => ({
    title: t("s3.planCreate", form.name),
    changes: [...createObjectStorage(full), ...connections.changes()],
    notes: connections.notes(),
    view: router.buildLocation(objectStorageLink(project, form)).href,
  })
  return (
    <CreateForm
      project={project}
      check={check}
      ask={ask}
      deployment={deployment}
      submit={() => {
        if (!check.check()) return
        planned.current = form
        void deployment.deploy(ask())
      }}
      action={t("create.button")}
      made={[
        { name: form.name, detail: t("deploy.storageOf", exact(full.storage, "bytes")) },
        ...(bucket ? [{ name: bucket, detail: t("s3.field.bucket") }] : []),
      ]}
      notes={[t("s3.oneCopy")]}
    >
      <div className="grid grid-cols-1 gap-5 sm:grid-cols-2">
        <StorageSizeField
          label={t("deploy.size")}
          storage={storage}
          storageClass={form.storageClass}
          value={form.storage}
          bad={check.tried && storageBad}
          onChange={(value) => set({ storage: value })}
        />
        <NameField
          label={t("s3.field.bucket")}
          hint={t("s3.bucketHint")}
          error={check.tried && bucketIssue ? t(`s3.bucket.${bucketIssue}`) : undefined}
          value={bucket}
          onChange={setBucket}
        />
      </div>
      <NameField
        label={t("db.field.name")}
        error={check.tried && nameIssue ? t(`s3.name.${nameIssue}`) : undefined}
        value={form.name}
        onChange={(name) => set({ name })}
      />
      <UsedBy {...connections.fieldProps} />
      <More refused={check.tried && !!connections.problem}>
        <ConnectionVariables {...connections.fieldProps} tried={check.tried} />
        <StorageClassField
          storage={storage}
          value={form.storageClass}
          onChange={(name) => set({ storageClass: chosenClass(storage, name) })}
        />
      </More>
    </CreateForm>
  )
}
