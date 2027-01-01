// The addresses people reach the cluster on, where the cluster cannot tell them itself: the ones
// a domain points to, and the one kubectl connects to.
import { useMutation, useQuery } from "@tanstack/react-query"
import { useState, type Dispatch, type SetStateAction } from "react"
import { toast } from "sonner"
import PlusIcon from "~icons/ph/plus"

import { reading, type Schemas } from "@/api/client"
import { domainsQuery, publicAddressesQuery } from "@/api/queries/settings"
import { refresh, setQueryData } from "@/api/query-client"
import * as zeabur from "@/api/zeabur"
import { FormField } from "@/components/form-field"
import { useT, type Translate } from "@/i18n"
import { nextRowId } from "@/lib/row-id"
import { recordType } from "@/model/domains"
import { RemoveRowButton } from "@/routes/cluster/section"
import { mayChange, SaveDrawer, SettingLine, useUnread } from "@/routes/cluster/setting-row"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

type Setting = Schemas.PublicAddressesSetting

function useSetting() {
  const query = useQuery(publicAddressesQuery)
  const unread = useUnread()(query)
  const setting = query.data
  return { setting, unread, editable: setting && !unread && mayChange(setting) }
}

function useSave() {
  const t = useT()
  return useMutation({
    mutationFn: async (change: Schemas.PublicAddressesChange) =>
      await zeabur.setPublicAddresses(change),
    onSuccess: (next) => {
      setQueryData(publicAddressesQuery, next)
      void refresh(domainsQuery, true)
      toast.success(t("settings.storeSaved"))
    },
  })
}

/** What is said of the addresses when the cluster gave none. */
const FOUND_NONE = {
  loading: "common.loading",
  failed: "clusterSettings.unread",
  known: "clusterSettings.address.none",
} as const

export function PublicAddress() {
  const t = useT()
  const { setting, unread, editable } = useSetting()
  // Without records of your own, these are the addresses the cluster found.
  const domains = reading(useQuery(domainsQuery))
  const found = domains.state === "known" ? domains.data.records : []
  if (!setting && !unread) return null
  const own = setting?.records ?? []
  const list = t(
    "common.list",
    (own.length > 0 ? own : found).map((r) => r.value),
  )
  const now =
    unread ??
    (own.length > 0
      ? t("clusterSettings.address.own", list)
      : found.length > 0
        ? t("clusterSettings.address.found", list)
        : t(FOUND_NONE[domains.state]))
  return (
    <SettingLine
      id="cluster-public-addresses"
      title={t("clusterSettings.address")}
      now={now}
      drawer={
        setting && editable
          ? (close) => <AddressDrawer setting={setting} found={found} onClose={close} />
          : undefined
      }
    />
  )
}

const newRow = (type = "", value = "") => ({ id: nextRowId(), type, value })
type AddressRow = ReturnType<typeof newRow>

/** The records as they are saved, or nothing while there is none or one has no type. */
function recordsIn(rows: readonly AddressRow[]): Schemas.DnsRecord[] | undefined {
  const records = rows
    .map(({ type, value }) => ({ type: type.trim().toUpperCase(), value: value.trim() }))
    .filter((r) => r.value !== "")
  return records.length > 0 && records.every((r) => r.type !== "") ? records : undefined
}

function foundText(t: Translate, found: readonly Schemas.DnsRecord[]): string {
  if (found.length === 0) return t("clusterSettings.address.useFoundHint")
  const values = found.map((r) => r.value)
  return t("clusterSettings.address.foundNow", t("common.list", values))
}

function AddressDrawer({
  setting,
  found,
  onClose,
}: {
  setting: Setting
  found: Schemas.DnsRecord[]
  onClose: () => void
}) {
  const t = useT()
  const saved = setting.records ?? []
  const [own, setOwn] = useState(saved.length > 0)
  const [rows, setRows] = useState(() =>
    saved.length > 0 ? saved.map((r) => newRow(r.type, r.value)) : [newRow()],
  )
  const save = useSave()
  const records = own ? recordsIn(rows) : []
  return (
    <SaveDrawer
      title={t("clusterSettings.address")}
      value={records && { records }}
      save={save}
      note={t("clusterSettings.address.note")}
      onClose={onClose}
    >
      <RadioGroup
        aria-label={t("clusterSettings.address")}
        value={own ? "own" : "found"}
        onValueChange={(next) => setOwn(next === "own")}
      >
        <RadioOption
          value="found"
          label={t("clusterSettings.address.useFound")}
          description={foundText(t, saved.length === 0 ? found : [])}
        />
        <RadioOption
          value="own"
          label={t("clusterSettings.address.useOwn")}
          description={t("clusterSettings.address.useOwnHint")}
        />
      </RadioGroup>
      {own ? <Addresses rows={rows} setRows={setRows} /> : null}
    </SaveDrawer>
  )
}

/** The records in their order. The type follows from the address, and can be written by hand. */
function Addresses({
  rows,
  setRows,
}: {
  rows: AddressRow[]
  setRows: Dispatch<SetStateAction<AddressRow[]>>
}) {
  const t = useT()
  const patch = (id: AddressRow["id"], change: Partial<AddressRow>) =>
    setRows((list) => list.map((r) => (r.id === id ? { ...r, ...change } : r)))
  return (
    <fieldset className="flex flex-col gap-2">
      <legend className="mb-2 type-body font-medium text-main">
        {t("clusterSettings.address.field")}
      </legend>
      {rows.map(({ id, type, value }, index) => (
        <span key={id} className="flex items-center gap-2">
          <Input
            mono
            value={value}
            placeholder="203.0.113.10"
            autoComplete="off"
            spellCheck={false}
            aria-label={t("clusterSettings.address.value", index + 1)}
            className="min-w-0 flex-1"
            onChange={(event) =>
              patch(id, {
                value: event.target.value,
                type: recordType(type, event.target.value.trim()),
              })
            }
          />
          <Input
            mono
            value={type}
            placeholder="A"
            autoComplete="off"
            spellCheck={false}
            maxLength={10}
            aria-label={t("clusterSettings.address.type", index + 1)}
            className="w-24"
            onChange={(event) => patch(id, { type: event.target.value.toUpperCase() })}
          />
          {rows.length > 1 ? (
            <RemoveRowButton
              label={t("domains.remove", value || String(index + 1))}
              index={index}
              setRows={setRows}
            />
          ) : null}
        </span>
      ))}
      <p className="text-xs text-secondary">{t("clusterSettings.address.fieldHint")}</p>
      <div>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          onClick={() => setRows((list) => [...list, newRow()])}
        >
          <PlusIcon aria-hidden="true" data-icon="inline-start" />
          {t("clusterSettings.address.another")}
        </Button>
      </div>
    </fieldset>
  )
}

export function KubectlAddress() {
  const t = useT()
  const { setting, unread, editable } = useSetting()
  if (!setting && !unread) return null
  return (
    <SettingLine
      title={t("clusterSettings.kubectl")}
      now={
        unread ??
        (setting?.apiServer ? (
          <span translate="no">{setting.apiServer}</span>
        ) : (
          t("clusterSettings.kubectl.none")
        ))
      }
      drawer={
        setting && editable
          ? (close) => <KubectlDrawer setting={setting} onClose={close} />
          : undefined
      }
    />
  )
}

function KubectlDrawer({ setting, onClose }: { setting: Setting; onClose: () => void }) {
  const t = useT()
  const [address, setAddress] = useState(setting.apiServer ?? "")
  const save = useSave()
  const typed = address.trim()
  const valid = typed === "" || /^https:\/\/[^\s/]+/.test(typed)
  return (
    <SaveDrawer
      title={t("clusterSettings.kubectl")}
      value={valid ? { apiServer: typed } : undefined}
      save={save}
      onClose={onClose}
    >
      <FormField
        label={t("clusterSettings.kubectl.field")}
        hint={t("clusterSettings.kubectl.hint")}
        // `https://` is not wrong while it is being typed.
        errors={valid || "https://".startsWith(typed) ? [] : [t("clusterSettings.kubectl.invalid")]}
      >
        <Input
          mono
          value={address}
          placeholder="https://k8s.example.com:6443"
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => setAddress(event.target.value)}
        />
      </FormField>
    </SaveDrawer>
  )
}
