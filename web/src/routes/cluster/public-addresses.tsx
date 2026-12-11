// Cluster → Overview → Public addresses: the DNS records a domain should have and the Kubernetes
// API address, where the cluster's own objects do not say them.
import { useMutation, useQuery } from "@tanstack/react-query"
import { useId, useState } from "react"
import { toast } from "sonner"
import PencilSimpleIcon from "~icons/ph/pencil-simple"
import PlusIcon from "~icons/ph/plus"
import XIcon from "~icons/ph/x"

import { type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { domainsQuery, publicAddressesQuery, refresh, setQueryData } from "@/api/queries"
import { CopyButton } from "@/components/bits"
import { GateTip, gateOf } from "@/components/gate"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { nextRowId } from "@/lib/row-id"
import { Section } from "@/routes/cluster/section"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"

type Setting = Schemas.PublicAddressesSetting
type Change = Schemas.PublicAddresses

const newRow = (type = "A", value = "") => ({ id: nextRowId(), type, value })

export function PublicAddressesSection() {
  const t = useT()
  const query = useQuery(publicAddressesQuery)
  const data = query.data
  const gate = gateOf("changePublicAddresses", data?.canChange, "cluster")
  const [editing, setEditing] = useState(false)
  const save = useMutation({
    mutationFn: async (change: Change) => await zeabur.setPublicAddresses(change),
    onSuccess: (next) => {
      setQueryData(publicAddressesQuery, next)
      void refresh(domainsQuery, true)
      setEditing(false)
      toast.success(t("publicAddresses.saved"))
    },
  })
  if (!data) return null
  const records = data.records ?? []
  return (
    <Section
      id="cluster-public-addresses"
      title={t("publicAddresses.title")}
      action={
        editing || !data.storedIn ? null : (
          <GateTip gate={gate}>
            <Button size="sm" variant="outline" onClick={() => setEditing(true)}>
              <PencilSimpleIcon aria-hidden="true" data-icon="inline-start" />
              {t("publicAddresses.edit")}
            </Button>
          </GateTip>
        )
      }
    >
      <p className="type-body text-secondary">{t("publicAddresses.lead")}</p>
      {editing ? (
        <Editor
          setting={data}
          pending={save.isPending}
          onSave={(change) => save.mutate(change)}
          onCancel={() => {
            save.reset()
            setEditing(false)
          }}
        />
      ) : (
        <dl className="flex flex-col divide-y divide-main rounded-lg border border-main bg-card">
          <div className="flex min-w-0 flex-col gap-2 px-4 py-2.5">
            <dt className="font-medium">{t("publicAddresses.records")}</dt>
            <dd className="text-sm">
              {records.length > 0 ? (
                <RecordList records={records} />
              ) : (
                <span className="text-secondary">{t("publicAddresses.recordsUnset")}</span>
              )}
            </dd>
          </div>
          <div className="flex min-w-0 flex-col gap-2 px-4 py-2.5">
            <dt className="font-medium">{t("publicAddresses.apiServer")}</dt>
            <dd className="text-sm">
              {data.apiServer ? (
                <span className="flex min-w-0 items-center gap-1 font-mono text-xs" translate="no">
                  <span className="truncate" title={data.apiServer}>
                    {data.apiServer}
                  </span>
                  <CopyButton value={data.apiServer} />
                </span>
              ) : (
                <span className="text-secondary">{t("publicAddresses.apiServerUnset")}</span>
              )}
            </dd>
          </div>
        </dl>
      )}
      {save.isError ? <Problem error={save.error} what={t("publicAddresses.title")} /> : null}
    </Section>
  )
}

function RecordList({ records }: { records: Schemas.DnsRecord[] }) {
  return (
    <ul className="flex flex-col gap-1" translate="no">
      {records.map((record) => (
        <li
          key={`${record.type}/${record.value}`}
          className="grid grid-cols-record-phone items-center gap-x-3 font-mono text-xs"
        >
          <span className="font-medium">{record.type}</span>
          <span className="truncate" title={record.value}>
            {record.value}
          </span>
        </li>
      ))}
    </ul>
  )
}

function Editor({
  setting,
  pending,
  onSave,
  onCancel,
}: {
  setting: Setting
  pending: boolean
  onSave: (change: Change) => void
  onCancel: () => void
}) {
  const t = useT()
  const apiId = useId()
  const [rows, setRows] = useState(() => {
    const records = setting.records ?? []
    return records.length > 0 ? records.map((r) => newRow(r.type, r.value)) : [newRow()]
  })
  const [apiServer, setApiServer] = useState(setting.apiServer ?? "")
  const set = (index: number, field: "type" | "value", text: string) =>
    setRows((list) => list.map((r, i) => (i === index ? { ...r, [field]: text } : r)))
  const change = (): Change => ({
    records: rows
      .filter((r) => r.value.trim() !== "")
      .map((r) => ({ type: r.type.trim().toUpperCase(), value: r.value.trim() })),
    apiServer: apiServer.trim() || null,
  })
  const isSet = (setting.records ?? []).length > 0 || Boolean(setting.apiServer)
  return (
    <form
      className="flex flex-col gap-4 rounded-xl border border-main bg-card p-5"
      onSubmit={(event) => {
        event.preventDefault()
        onSave(change())
      }}
    >
      <div className="flex flex-col gap-2">
        <p className="font-medium">{t("publicAddresses.records")}</p>
        <p className="type-meta text-muted-foreground">{t("publicAddresses.recordsLead")}</p>
        <ul className="flex flex-col gap-2">
          {rows.map(({ id, type, value }, index) => (
            <li key={id} className="flex items-center gap-2">
              <Input
                size="sm"
                mono
                value={type}
                placeholder="A"
                autoComplete="off"
                spellCheck={false}
                maxLength={10}
                aria-label={t("publicAddresses.recordType", index + 1)}
                className="w-24"
                onChange={(event) => set(index, "type", event.target.value)}
              />
              <Input
                size="sm"
                mono
                value={value}
                placeholder="203.0.113.10"
                autoComplete="off"
                spellCheck={false}
                aria-label={t("publicAddresses.recordValue", index + 1)}
                className="min-w-0 flex-1"
                onChange={(event) => set(index, "value", event.target.value)}
              />
              <Button
                type="button"
                size="icon-xs"
                variant="muted"
                aria-label={t("publicAddresses.remove", value || String(index + 1))}
                title={t("publicAddresses.remove", value || String(index + 1))}
                onClick={() => setRows((list) => list.filter((_, i) => i !== index))}
              >
                <XIcon aria-hidden="true" />
              </Button>
            </li>
          ))}
        </ul>
        <div>
          <Button
            type="button"
            size="xs"
            variant="outline"
            onClick={() => setRows((list) => [...list, newRow()])}
          >
            <PlusIcon aria-hidden="true" data-icon="inline-start" />
            {t("publicAddresses.add")}
          </Button>
        </div>
      </div>
      <div className="flex flex-col gap-2">
        <label htmlFor={apiId} className="font-medium">
          {t("publicAddresses.apiServer")}
        </label>
        <p className="type-meta text-muted-foreground">{t("publicAddresses.apiServerLead")}</p>
        <Input
          id={apiId}
          size="sm"
          mono
          value={apiServer}
          placeholder="https://k8s.example.com:6443"
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => setApiServer(event.target.value)}
        />
      </div>
      <div className="flex flex-wrap justify-end gap-2">
        {isSet ? (
          <Button
            size="sm"
            variant="ghost"
            type="button"
            disabled={pending}
            className="mr-auto"
            onClick={() => onSave({ records: [], apiServer: null })}
          >
            {t("publicAddresses.clear")}
          </Button>
        ) : null}
        <Button size="sm" variant="ghost" type="button" onClick={onCancel}>
          {t("edit.cancel")}
        </Button>
        <Button size="sm" type="submit" disabled={pending}>
          {t("publicAddresses.save")}
        </Button>
      </div>
    </form>
  )
}
