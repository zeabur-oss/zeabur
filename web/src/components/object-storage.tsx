import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import PlusIcon from "~icons/ph/plus"

import type { Schemas } from "@/api/client"
import { objectStorageQuery } from "@/api/queries"
import { useOpenAdd } from "@/components/add/open-add"
import { GateTip, useGate } from "@/components/gate"
import { StatusPill } from "@/components/status"
import { useT } from "@/i18n"
import { objectStorageLink } from "@/lib/place"
import { dbWord } from "@/model/databases"
import { type ObjectStorage } from "@/model/object-storage"
import { Button } from "@zeabur-oss/design-system/components/button"
import { isNotInstalled, isRefused } from "@/lib/status"
import { storeTitle } from "@/model/rename"

type Data = Schemas.ProjectObjectStorage

export const useObjectStorage = (project: string) => useQuery(objectStorageQuery(project))

export function ObjectStorageState({
  store,
  size = "sm",
}: {
  store: ObjectStorage
  size?: "sm" | "md"
}) {
  const t = useT()
  return (
    <StatusPill health={store.status.health} size={size}>
      {store.status.word === "ready"
        ? t(dbWord(store.status))
        : `${t(dbWord(store.status))}${t("common.sep")}${t("db.membersReady", store.ready, store.members)}`}
    </StatusPill>
  )
}

export function ObjectStorageRow({ project, store }: { project: string; store: ObjectStorage }) {
  const t = useT()
  return (
    <li className="flex items-center gap-2.5 border-t border-rule py-2.75">
      <div className="flex min-w-0 flex-1 flex-col">
        <Link
          {...objectStorageLink(project, store)}
          className="truncate type-mono hover:underline"
          translate="no"
        >
          {storeTitle(store)}
        </Link>
        <span className="truncate type-meta text-muted-foreground">
          {t("s3.engine")}
          {t("common.sep")}
          {t("s3.bucketCount", store.buckets.length)}
        </span>
      </div>
      <ObjectStorageState store={store} />
    </li>
  )
}

/** Why stores cannot be listed or created: no operator, or no right to read them. */
export function ObjectStorageNotes({ data }: { data: Data }) {
  const t = useT()
  if (isRefused(data.error))
    return (
      <p className="border-t border-rule py-2.5 type-meta text-muted-foreground">
        {t("s3.refused")}
      </p>
    )
  if (!isNotInstalled(data.error)) return null
  return (
    <p className="border-t border-rule py-2.5 type-meta text-muted-foreground">
      {t("s3.noOperator")}
      {t("common.gap")}
      <Link to="/cluster/components" className="text-foreground hover:underline">
        {t("backups.seeComponents")}
      </Link>
    </p>
  )
}

/** Opens the form of new object storage, when the operator is installed. */
export function NewObjectStorageButton({
  project,
  data,
  size = "xs",
}: {
  project: string
  data: Data
  size?: "xs" | "sm"
}) {
  const t = useT()
  const open = useOpenAdd()
  const gate = useGate(project, "changeObjectStorage")
  if (data.error) return null
  return (
    <GateTip gate={gate}>
      <Button variant="outline" size={size} onClick={() => open(project, "objectStorage")}>
        <PlusIcon aria-hidden="true" data-icon="inline-start" />
        {t("s3.new")}
      </Button>
    </GateTip>
  )
}
