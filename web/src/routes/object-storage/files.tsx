// An object store's Files tab: a bucket's folders and objects, read and changed through the store's
// S3 gateway by Zeabur, which holds the keys.
import HardDrivesIcon from "~icons/ph/hard-drives"

import { pathOf, prefixOf, type BucketPlace } from "@/api/bucket-files"
import { toProblem } from "@/api/client"
import { EmptyPage } from "@/components/empty-page"
import { FileManager } from "@/components/files/manager"
import { useSize } from "@/components/files/uploads"
import { useGate, useGateReason } from "@/components/gate"
import { Problem } from "@/components/problem"
import { isRefusal, Refused } from "@/components/refused"
import { useT } from "@/i18n"
import { named } from "@/lib/named"
import type { ObjectStorage } from "@/model/object-storage"
import { bucketSource } from "@/routes/object-storage/bucket-source"
import { bucketsUnread } from "@/routes/object-storage/buckets"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Select } from "@zeabur-oss/design-system/components/select"

/** A folder of a bucket, or an object open in it. */
export interface BucketAt {
  bucket: string
  prefix?: string
  file?: string
}

export function BucketFilesTab({
  project,
  store,
  bucket: asked,
  prefix = "",
  file,
  onOpen,
  onOverview,
}: {
  project: string
  store: ObjectStorage
  bucket?: string
  prefix?: string
  file?: string
  onOpen: (at: BucketAt) => void
  onOverview: () => void
}) {
  const t = useT()
  const size = useSize()
  const why = useGateReason()(useGate(project, "changeObjectStorage"))
  if (store.httpsOnly)
    return (
      <EmptyPage
        icon={HardDrivesIcon}
        title={t("bucketFiles.httpsOnly")}
        text={t("bucketFiles.httpsOnlyText")}
      />
    )
  const unread = bucketsUnread(store.errors)
  if (store.buckets.length === 0)
    return unread ? (
      <EmptyPage icon={HardDrivesIcon} title={t("s3.bucketsUnread")} />
    ) : (
      <NoBuckets onOverview={onOverview} />
    )
  const bucket = named(store.buckets, asked, (b) => b.s3Name)?.s3Name
  if (bucket === undefined)
    return <MissingBucket unread={unread} asked={asked} store={store} onOpen={onOpen} />
  const place: BucketPlace = { project, store: store.name, bucket }
  return (
    <FileManager
      key={`${store.name}/${bucket}`}
      source={bucketSource(place, why)}
      at={{ folder: pathOf(prefix), file }}
      places={store.buckets.map((b) => ({
        key: b.s3Name,
        name: b.s3Name,
        mark: "bucket",
        note: b.usedBytes == null ? undefined : size(b.usedBytes),
        current: b.s3Name === bucket,
        onOpen: () => onOpen({ bucket: b.s3Name }),
      }))}
      placesTitle={t("bucketFiles.buckets")}
      renderProblem={(error) => {
        const problem = toProblem(error)
        return isRefusal(problem) ? (
          <Refused refusal={problem} what={t("bucketFiles.refusedWhat", bucket)} />
        ) : (
          <Problem problem={problem} />
        )
      }}
      onGo={(at) => onOpen({ bucket, prefix: prefixOf(at.folder) || undefined, file: at.file })}
    />
  )
}

function MissingBucket({
  unread,
  asked,
  store,
  onOpen,
}: {
  unread?: boolean
  asked?: string
  store: ObjectStorage
  onOpen: (at: BucketAt) => void
}) {
  const t = useT()
  return (
    <EmptyPage
      icon={HardDrivesIcon}
      title={unread ? t("s3.bucketsUnread") : t("bucketFiles.gone", asked ?? "")}
      text={unread ? undefined : t("bucketFiles.goneText")}
    >
      <Select
        size="sm"
        aria-label={t("bucketFiles.choose")}
        value=""
        onValueChange={(next) => onOpen({ bucket: next })}
        items={[
          { value: "", label: t("bucketFiles.choose") },
          ...store.buckets.map((b) => ({ value: b.s3Name, label: b.s3Name })),
        ]}
      />
    </EmptyPage>
  )
}

function NoBuckets({ onOverview }: { onOverview: () => void }) {
  const t = useT()
  return (
    <EmptyPage icon={HardDrivesIcon} title={t("s3.noBuckets")} text={t("bucketFiles.noBuckets")}>
      <Button variant="outline" size="sm" onClick={onOverview}>
        {t("bucketFiles.openOverview")}
      </Button>
    </EmptyPage>
  )
}
