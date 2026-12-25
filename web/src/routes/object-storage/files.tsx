// An object store's Files tab: a bucket's folders and objects, read and changed through the store's
// S3 gateway by Zeabur, which holds the keys.
import { pathOf, prefixOf, type BucketPlace } from "@/api/bucket-files"
import { toProblem } from "@/api/client"
import { FileManager } from "@/components/files/manager"
import { useSize } from "@/components/files/uploads"
import { useGate, useGateReason } from "@/components/gate"
import { Problem } from "@/components/problem"
import { isRefusal, Refused } from "@/components/refused"
import { useT } from "@/i18n"
import type { ObjectStorage } from "@/model/object-storage"
import { bucketSource } from "@/routes/object-storage/bucket-source"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
} from "@zeabur-oss/design-system/components/empty"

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
  const bucket = (store.buckets.find((b) => b.s3Name === asked) ?? store.buckets[0])?.s3Name
  if (bucket === undefined) return <NoBuckets onOverview={onOverview} />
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

function NoBuckets({ onOverview }: { onOverview: () => void }) {
  const t = useT()
  return (
    <Empty size="sm">
      <EmptyHeader>
        <EmptyDescription>{t("bucketFiles.noBuckets")}</EmptyDescription>
      </EmptyHeader>
      <EmptyContent>
        <Button variant="outline" size="sm" onClick={onOverview}>
          {t("bucketFiles.openOverview")}
        </Button>
      </EmptyContent>
    </Empty>
  )
}
