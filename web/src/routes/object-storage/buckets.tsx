// The buckets of an object store: how much each holds, its files, adding one and deleting one.
import { useState } from "react"
import DotsThreeIcon from "~icons/ph/dots-three"
import PlusIcon from "~icons/ph/plus"

import * as zeabur from "@/api/zeabur"
import { EmptyLine } from "@/components/empty-page"
import { NameField } from "@/components/form-field"
import { useGate } from "@/components/gate"
import { Group, GroupAction, GroupRow } from "@/components/group"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { useDraftPlanner, usePlanStep } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { StatusPill } from "@/components/status"
import { useT } from "@/i18n"
import { unreadAsWhole } from "@/lib/status"
import { useQuantityFormat } from "@/lib/quantity"
import { bucketProblem, type Bucket, type ObjectStorage } from "@/model/object-storage"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"

export const bucketsUnread = (errors: ObjectStorage["errors"]) =>
  errors?.some(
    (error) =>
      ["Bucket", "buckets"].includes(error.details?.kind ?? "") ||
      (error.details?.kind === "Seaweed" && unreadAsWhole([error])),
  )

export function Buckets({
  project,
  store,
  onFiles,
}: {
  project: string
  store: ObjectStorage
  onFiles: (bucket: string) => void
}) {
  const t = useT()
  const { open } = useGate(project, "changeObjectStorage")
  const planner = useDraftPlanner(project)
  const [adding, setAdding] = useState(false)
  const remove = (bucket: Bucket) =>
    planner.ask(zeabur.planDeleteBucket(project, store.name, bucket.s3Name), {
      title: t("s3.deleteBucket", bucket.s3Name),
      notes:
        bucket.deletesContents == null
          ? []
          : [t(bucket.deletesContents ? "s3.deletesFiles" : "s3.keepsFiles", bucket.s3Name)],
    })
  return (
    <Group
      id="s3-buckets"
      title={t("s3.buckets")}
      action={
        open ? (
          <GroupAction onClick={() => setAdding(true)}>
            <PlusIcon aria-hidden="true" className="size-3.5" />
            {t("s3.newBucket")}
          </GroupAction>
        ) : null
      }
    >
      {store.buckets.length === 0 ? (
        <EmptyLine>
          {t(bucketsUnread(store.errors) ? "s3.bucketsUnread" : "s3.noBuckets")}
        </EmptyLine>
      ) : (
        <ul className="divide-y divide-main">
          {store.buckets.map((bucket) => (
            <li key={bucket.name}>
              <BucketRow
                bucket={bucket}
                onFiles={() => onFiles(bucket.s3Name)}
                onDelete={open ? () => remove(bucket) : undefined}
              />
            </li>
          ))}
        </ul>
      )}
      {adding ? (
        <NewBucketDrawer project={project} store={store} onClose={() => setAdding(false)} />
      ) : null}
      {planner.dialog}
    </Group>
  )
}

function BucketRow({
  bucket,
  onFiles,
  onDelete,
}: {
  bucket: Bucket
  onFiles: () => void
  /** Left out for a person who may not. */
  onDelete?: () => void
}) {
  const t = useT()
  const { memory } = useQuantityFormat()
  const { s3Name: name, usedBytes, objects } = bucket
  const usage = [
    usedBytes == null ? undefined : memory(usedBytes),
    objects == null ? undefined : t("s3.objects", objects),
  ].filter(Boolean)
  return (
    <GroupRow
      title={<span translate="no">{name}</span>}
      sub={
        <>
          {usage.join(t("common.sep")) || t("s3.noUsage")}
          {bucket.message ? <span className="block wrap-anywhere">{bucket.message}</span> : null}
        </>
      }
    >
      {bucket.phase && bucket.health !== "ok" ? (
        <StatusPill health={bucket.health} size="sm">
          {bucket.phase}
        </StatusPill>
      ) : null}
      <Button variant="ghost" size="sm" aria-label={`${t("s3.browse")} ${name}`} onClick={onFiles}>
        {t("s3.browse")}
      </Button>
      {onDelete ? (
        <Menu>
          <MenuTrigger
            render={
              <Button variant="ghost" size="icon-sm" aria-label={t("connect.actionsFor", name)} />
            }
          >
            <DotsThreeIcon aria-hidden="true" />
          </MenuTrigger>
          <MenuContent align="end">
            <MenuItem onClick={onDelete}>{t("s3.deleteBucket", name)}</MenuItem>
          </MenuContent>
        </Menu>
      ) : null}
    </GroupRow>
  )
}

function NewBucketDrawer({
  project,
  store,
  onClose,
}: {
  project: string
  store: ObjectStorage
  onClose: () => void
}) {
  const t = useT()
  const [name, setName] = useState("")
  const [tried, setTried] = useState(false)
  const [failure, setFailure] = useState<unknown>(undefined)
  const step = usePlanStep(project, onClose)
  const problem = bucketProblem(
    name,
    store.buckets.map((b) => b.s3Name),
  )
  const review = (yaml?: boolean) => {
    setTried(true)
    if (problem) return
    setFailure(undefined)
    void zeabur
      .planNewBucket(project, store.name, { bucket: name })
      .then(({ changes }) =>
        step.plan({ title: t("s3.planBucket", name, store.name), changes, yaml }),
      )
      .catch(setFailure)
  }
  return (
    <PlanDrawer
      step={step}
      onClose={onClose}
      title={t("s3.newBucket")}
      footer={<ReviewFooter onCancel={onClose} onReview={review} yaml label={t("action.create")} />}
    >
      <ReviewForm onReview={review}>
        <NameField
          label={t("s3.field.bucket")}
          hint={t("s3.bucketRule")}
          error={tried && problem ? t(`s3.bucket.${problem}`) : undefined}
          value={name}
          onChange={setName}
        />
        {failure ? <Problem error={failure} /> : null}
      </ReviewForm>
    </PlanDrawer>
  )
}
