import { useState } from "react"

import * as zeabur from "@/api/zeabur"
import { AmountInput } from "@/components/amount-input"
import { FormField } from "@/components/form-field"
import { GateNote, GateTip, useGate } from "@/components/gate"
import { useDraftPlanner } from "@/components/plan/planner"
import { ManagedNote, NameGroup, type Renaming } from "@/components/rename"
import { kindWord, useGrowth } from "@/components/storage-class"
import { CreatedAt, ObjectYaml } from "@/components/store-detail"
import { useT } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
import { storageProblem } from "@/model/databases"
import { storeAddress, type ObjectStorage } from "@/model/object-storage"
import { nameRoot } from "@/model/rename"
import type { ServiceMode } from "@/routes/search"
import { ModeSwitch } from "@/routes/service/views"
import { Button } from "@zeabur-oss/design-system/components/button"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"

export const storeRenaming = (store: ObjectStorage): Renaming => ({
  name: store.name,
  displayName: store.displayName,
  fallback: store.name,
  tool: store.provenance.tool,
  action: "changeObjectStorage",
  change: (displayName) => nameRoot(storeAddress(store), displayName),
})

/** The volume servers' disk and the name; or, in its YAML view, the operator's object. */
export function ObjectStorageSettings({
  project,
  store,
  mode,
  onMode,
}: {
  project: string
  store: ObjectStorage
  mode?: ServiceMode
  onMode: (mode?: ServiceMode) => void
}) {
  const renaming = storeRenaming(store)
  return (
    <div className="flex flex-col gap-6">
      <ModeSwitch tab="settings" mode={mode} onMode={onMode} />
      {mode === "yaml" ? (
        <ObjectYaml project={project} address={storeAddress(store)} />
      ) : (
        <>
          <ManagedNote tool={renaming.tool} />
          {store.patchVersion ? (
            <PatchUpdate project={project} store={store} version={store.patchVersion} />
          ) : null}
          <Storage key={store.storage} project={project} store={store} />
          <NameGroup project={project} renaming={renaming} />
          <CreatedAt at={store.createdAt} />
        </>
      )}
    </div>
  )
}

function PatchUpdate({
  project,
  store,
  version,
}: {
  project: string
  store: ObjectStorage
  version: string
}) {
  const t = useT()
  const planner = useDraftPlanner(project)
  const gate = useGate(project, "changeObjectStorage")
  const label = t("components.updateTo", version)
  const review = () =>
    planner.ask(zeabur.planStoreUpdate(project, store.name, { version }), {
      title: label,
      summary: {
        lines: [
          t("s3.updateRestarts"),
          ...(store.version ? [t("s3.updateNoReturn", store.version)] : []),
        ],
        action: label,
      },
    })
  return (
    <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-v2-border bg-card p-5">
      <div className="flex min-w-0 flex-1 flex-col gap-1 text-sm">
        <p>SeaweedFS {store.version}</p>
        <p className="text-muted-foreground">{t("s3.updateRestarts")}</p>
      </div>
      <GateTip gate={gate}>
        <Button size="sm" type="button" onClick={review}>
          {label}
        </Button>
      </GateTip>
      {planner.dialog}
    </div>
  )
}

function Storage({ project, store }: { project: string; store: ObjectStorage }) {
  const t = useT()
  const { amount } = useQuantityFormat()
  const gate = useGate(project, "changeObjectStorage")
  const planner = useDraftPlanner(project)
  const [storage, setStorage] = useState(store.storage ?? "")
  const [tried, setTried] = useState(false)
  const { storageClass, fixed, description } = useGrowth(project, store.storageClass)
  const problem = storageProblem(store.storage, storage)
  const changed = storage.trim() !== (store.storage ?? "")
  const review = () => {
    setTried(true)
    if (problem) return
    planner.ask(zeabur.planStoreStorage(project, store.name, { storage: storage.trim() }), {
      title: t("s3.grow", store.name),
      summary: {
        lines: [
          t(
            "s3.growSentence",
            store.name,
            store.storage ? amount(store.storage, "bytes") : "—",
            amount(storage.trim(), "bytes"),
          ),
        ],
        action: t("action.grow", amount(storage.trim(), "bytes")),
      },
    })
  }
  return (
    <form
      className="flex min-w-0 flex-col gap-3"
      onSubmit={(event) => {
        event.preventDefault()
        review()
      }}
    >
      <SectionHeader id="storage-title" title={t("part.storage")} description={description} />
      <GateNote gate={gate} />
      <div className="flex flex-col gap-4 rounded-xl border border-v2-border bg-card p-5">
        <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-2">
          <FormField
            label={t("s3.field.storage")}
            hint={
              storageClass
                ? t("storage.option", kindWord(t, storageClass), storageClass.name, false)
                : undefined
            }
            errors={
              tried && problem
                ? [
                    problem === "shrink"
                      ? t("db.storage.shrink", amount(store.storage, "bytes"))
                      : t("db.storage.invalid"),
                  ]
                : []
            }
          >
            <AmountInput
              dimension="bytes"
              value={storage}
              disabled={!gate.open || fixed}
              onChange={setStorage}
            />
          </FormField>
        </div>
      </div>
      <div className="flex justify-end">
        <GateTip gate={gate}>
          <Button size="sm" type="submit" disabled={!changed}>
            {t("edit.review")}
          </Button>
        </GateTip>
      </div>
      {planner.dialog}
    </form>
  )
}
