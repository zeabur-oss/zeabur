// An object store's settings on one page: its version, its disk, its YAML, its name and deletion.
import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { useGate } from "@/components/gate"
import { useDraftPlanner } from "@/components/plan/planner"
import type { Renaming } from "@/components/rename"
import {
  ReadOnlySettings,
  SettingButton,
  SettingRow,
  SettingRows,
  SettingsGroup,
  YamlRow,
} from "@/components/setting-rows"
import { ObjectYaml } from "@/components/store-detail"
import { useT } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
import { storeAddress, type ObjectStorage } from "@/model/object-storage"
import { nameRoot, renamed } from "@/model/rename"
import type { ServiceMode } from "@/routes/search"
import {
  DiskGroup,
  EditBar,
  NameAndDeletion,
  SettingsOrYaml,
  summaryOf,
  useEdits,
  WhyFixed,
} from "@/routes/store/settings"

export const storeRenaming = (store: ObjectStorage): Renaming => ({
  name: store.name,
  displayName: store.displayName,
  fallback: store.name,
  tool: store.provenance.tool,
  action: "changeObjectStorage",
  change: (displayName) => nameRoot(storeAddress(store), displayName),
})

interface Props {
  project: string
  store: ObjectStorage
  mode?: ServiceMode
  onMode: (mode?: ServiceMode) => void
  onDelete: () => void
}

export function ObjectStorageSettings({ mode, onMode, ...props }: Props) {
  return (
    <SettingsOrYaml
      yaml={mode === "yaml"}
      onBack={() => onMode()}
      view={() => <ObjectYaml project={props.project} address={storeAddress(props.store)} />}
    >
      <Settings {...props} onYaml={() => onMode("yaml")} />
    </SettingsOrYaml>
  )
}

/** The size and the name as the person edits them, in words and as one draft. */
function useStoreEdit(project: string, store: ObjectStorage) {
  const t = useT()
  const { amount } = useQuantityFormat()
  const renaming = storeRenaming(store)
  const { before, value, change, reset } = useEdits({
    storage: store.storage ?? "",
    name: store.displayName ?? "",
  })
  const grown = value.storage !== before.storage
  const named = value.name !== before.name
  const size = (raw: string) => (raw ? amount(raw, "bytes") : t("form.notSet"))
  const nameOf = (name: string) => name.trim() || store.name
  const said = [
    grown && t("draft.fromTo", t("disk.title"), size(before.storage), size(value.storage)),
    named && t("draft.fromTo", t("part.display-name"), nameOf(before.name), nameOf(value.name)),
  ].filter((line) => line !== false)
  const plan = async (): Promise<Schemas.Draft> => {
    const disk = grown
      ? await zeabur.planStoreStorage(project, store.name, { storage: value.storage })
      : { changes: [], notes: [] }
    const name = named ? [renaming.change(renamed(value.name, renaming))] : []
    return { ...disk, changes: [...disk.changes, ...name] }
  }
  return { value, change, reset, said, plan }
}

function Settings({
  project,
  store,
  onYaml,
  onDelete,
}: Pick<Props, "project" | "store" | "onDelete"> & { onYaml: () => void }) {
  const t = useT()
  const gate = useGate(project, "changeObjectStorage")
  const renaming = storeRenaming(store)
  const { value, change, reset, said, plan } = useStoreEdit(project, store)
  const planner = useDraftPlanner(project, reset)
  return (
    <ReadOnlySettings value={!!renaming.tool || !gate.open}>
      <WhyFixed tool={renaming.tool} gate={gate} />
      <Version project={project} store={store} />
      <DiskGroup
        project={project}
        owned={store}
        label={t("disk.size")}
        value={value.storage}
        onChange={(storage) => change({ storage })}
      />
      <SettingsGroup title={t("settings.group.advanced")}>
        <YamlRow onOpen={onYaml} />
      </SettingsGroup>
      <NameAndDeletion
        renaming={renaming}
        createdAt={store.createdAt}
        name={value.name}
        onName={(name) => change({ name })}
        remove={{ label: t("s3.delete"), hint: t("settings.deleteHint"), onDelete }}
      />
      <EditBar
        said={said}
        onDiscard={reset}
        onReview={() =>
          planner.ask(plan(), {
            title: t("draft.title", store.name),
            summary: summaryOf(t, said),
          })
        }
      />
      {planner.dialog}
    </ReadOnlySettings>
  )
}

/** The version that runs, and the newer release of it when there is one. */
function Version({ project, store }: { project: string; store: ObjectStorage }) {
  const t = useT()
  const planner = useDraftPlanner(project)
  const { version, patchVersion } = store
  if (!version) return null
  const label = patchVersion ? t("components.updateTo", patchVersion) : ""
  return (
    <SettingsGroup title={t("db.field.version")}>
      <SettingRows id="version">
        <SettingRow
          label={`${t("s3.engine")} ${version}`}
          hint={patchVersion ? t("s3.updateRestarts") : undefined}
        >
          {patchVersion ? (
            <SettingButton
              onClick={() =>
                planner.ask(
                  zeabur.planStoreUpdate(project, store.name, { version: patchVersion }),
                  {
                    title: label,
                    summary: {
                      lines: [t("s3.updateRestarts"), t("s3.updateNoReturn", version)],
                      action: label,
                    },
                  },
                )
              }
            >
              {label}
            </SettingButton>
          ) : null}
        </SettingRow>
      </SettingRows>
      {planner.dialog}
    </SettingsGroup>
  )
}
