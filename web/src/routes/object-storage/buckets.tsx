// The buckets of an object store: how much each holds, its files, adding one and deleting one.
import { Card } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { useState } from "react"
import DotsThreeIcon from "~icons/ph/dots-three"
import PlusIcon from "~icons/ph/plus"

import * as zeabur from "@/api/zeabur"
import { EmptyLine } from "@/components/empty-page"
import { NameField } from "@/components/form-field"
import { useGate } from "@/components/gate"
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
      error.details?.kind === "Bucket" ||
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
    <Section
      id="s3-buckets"
      title={t("s3.buckets")}
      action={
        open ? (
          <Button variant="secondary" onClick={() => setAdding(true)}>
            <PlusIcon aria-hidden="true" />
            {t("s3.newBucket")}
          </Button>
        ) : null
      }
    >
      <Card>
        {store.buckets.length === 0 ? (
          <EmptyLine>
            {t(bucketsUnread(store.errors) ? "s3.bucketsUnread" : "s3.noBuckets")}
          </EmptyLine>
        ) : (
          <ul>
            {store.buckets.map((bucket) => (
              <BucketRow
                key={bucket.name}
                bucket={bucket}
                onFiles={() => onFiles(bucket.s3Name)}
                onDelete={open ? () => remove(bucket) : undefined}
              />
            ))}
          </ul>
        )}
      </Card>
      {adding ? (
        <NewBucketDrawer project={project} store={store} onClose={() => setAdding(false)} />
      ) : null}
      {planner.dialog}
    </Section>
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
    <ListRow
      title={<span translate="no">{name}</span>}
      description={
        <div className="flex min-w-0 flex-col gap-0.5">
          {usage.join(t("common.sep")) || t("s3.noUsage")}
          {bucket.message ? <span className="block wrap-anywhere">{bucket.message}</span> : null}
        </div>
      }
      actions={
        <>
          {" "}
          {bucket.phase && bucket.health !== "ok" ? (
            <StatusPill health={bucket.health}>{bucket.phase}</StatusPill>
          ) : null}
          <Button
            variant="ghost"
            className={onDelete ? undefined : "-me-3"}
            aria-label={`${t("s3.browse")} ${name}`}
            onClick={onFiles}
          >
            {t("s3.browse")}
          </Button>
          {onDelete ? (
            <Menu>
              <MenuTrigger
                render={<Button variant="ghost" icon aria-label={t("connect.actionsFor", name)} />}
              >
                <DotsThreeIcon aria-hidden="true" />
              </MenuTrigger>
              <MenuContent align="end">
                <MenuItem onClick={onDelete}>{t("s3.deleteBucket", name)}</MenuItem>
              </MenuContent>
            </Menu>
          ) : null}
        </>
      }
    />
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
  const review = () => {
    setTried(true)
    if (problem) return
    setFailure(undefined)
    void zeabur
      .planNewBucket(project, store.name, { bucket: name })
      .then(({ changes }) => step.plan({ title: t("s3.planBucket", name, store.name), changes }))
      .catch(setFailure)
  }
  return (
    <PlanDrawer
      step={step}
      onClose={onClose}
      title={t("s3.newBucket")}
      footer={<ReviewFooter onCancel={onClose} onReview={review} />}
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
