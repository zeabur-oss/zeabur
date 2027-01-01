// The addresses new services get: under a domain of your own, or under a name made from the
// cluster's IP address.
import { useMutation, useQuery } from "@tanstack/react-query"
import { useState, type Dispatch, type ReactNode, type SetStateAction } from "react"
import { toast } from "sonner"
import PlusIcon from "~icons/ph/plus"

import type { Schemas } from "@/api/client"
import { clusterQuery } from "@/api/queries/cluster"
import { domainsQuery } from "@/api/queries/settings"
import { refresh, setQueryData } from "@/api/query-client"
import * as zeabur from "@/api/zeabur"
import { CheckAgain, Records } from "@/components/domain-setup"
import { FormField } from "@/components/form-field"
import { StatusDot } from "@/components/status"
import { useT, type Translate } from "@/i18n"
import { nextRowId } from "@/lib/row-id"
import {
  cleanDomain,
  generatedDomain,
  isDomain,
  isGenerated,
  isSslip,
  recordsFor,
} from "@/model/domains"
import { RemoveRowButton } from "@/routes/cluster/section"
import { mayChange, SaveDrawer, SettingLine, useUnread } from "@/routes/cluster/setting-row"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

type Setting = Schemas.DomainsSetting
type Suffix = Schemas.SuffixCheck

const health = {
  pointsHere: "ok",
  missing: "fail",
  elsewhere: "warn",
  unknown: "idle",
} as const satisfies Record<Suffix["dns"], Schemas.Health>

/** An example of a new address, or the first domain whose addresses do not work. */
function stateOf(
  t: Translate,
  suffixes: readonly Suffix[],
): { text: string; health?: Schemas.Health } {
  const [first] = suffixes
  if (!first) return { text: t("clusterSettings.host.none") }
  const off = suffixes.find((s) => s.dns === "missing" || s.dns === "elsewhere")
  if (off)
    return {
      text: t(off.movedTo ? "clusterSettings.host.moved" : "clusterSettings.host.off", off.name),
      health: "warn",
    }
  if (first.dns === "unknown") return { text: t("clusterSettings.host.unknown", first.name) }
  if (first.sslip) return { text: t("clusterSettings.host.generated", first.name) }
  return { text: t("clusterSettings.host.now", first.name, suffixes.length - 1) }
}

export function NewServiceDomain() {
  const t = useT()
  const query = useQuery(domainsQuery)
  const unread = useUnread()(query)
  const setting = query.data
  if (!setting && !unread) return null
  const now: { text?: string; health?: Schemas.Health } =
    setting && !unread ? stateOf(t, setting.suffixes) : { text: unread }
  return (
    <SettingLine
      id="cluster-domains"
      title={t("clusterSettings.host")}
      now={now.text}
      health={now.health}
      button={
        setting?.suffixes.every((s) => s.sslip && !s.movedTo)
          ? t("clusterSettings.host.useOwn")
          : undefined
      }
      drawer={
        setting && !unread && mayChange(setting)
          ? (close) => (
              <DomainDrawer
                setting={setting}
                checking={query.isFetching}
                onCheck={() => void query.refetch()}
                onClose={close}
              />
            )
          : undefined
      }
    />
  )
}

const newRow = (name = "") => ({ id: nextRowId(), name })
type DomainRow = ReturnType<typeof newRow>

/** The domains to start from. One generated name is not a domain of your own. */
function startRows({ suffixes }: Setting): DomainRow[] {
  const names = isGenerated(suffixes) ? [] : suffixes.map((s) => s.movedTo ?? s.name)
  return (names.length > 0 ? names : [""]).map((name) => newRow(name))
}

/** The domains as they are saved, or nothing while one of them is not a domain. */
function domainsIn(rows: readonly DomainRow[]): string[] | undefined {
  const names = rows.map((r) => cleanDomain(r.name)).filter(Boolean)
  return names.length > 0 && names.every((name) => isDomain(name)) ? names : undefined
}

function useSave() {
  const t = useT()
  return useMutation({
    mutationFn: async (suffixes: string[] | null) => await zeabur.setDomains({ suffixes }),
    onSuccess: (next) => {
      setQueryData(domainsQuery, next)
      void refresh(clusterQuery, true)
      toast.success(t("settings.storeSaved"))
    },
  })
}

function DomainDrawer({
  setting,
  checking,
  onCheck,
  onClose,
}: {
  setting: Setting
  checking: boolean
  onCheck: () => void
  onClose: () => void
}) {
  const t = useT()
  const generated = generatedDomain(setting)
  const moved = setting.suffixes.find((s) => s.movedTo)
  const [picked, setPicked] = useState(!(moved && isGenerated(setting.suffixes)))
  const own = picked || !generated
  const [rows, setRows] = useState(() => startRows(setting))
  const save = useSave()
  return (
    <SaveDrawer
      title={t("clusterSettings.host")}
      value={own ? domainsIn(rows) : [generated]}
      save={save}
      note={t("clusterSettings.host.existing")}
      reset={setting.source === "setting" ? { label: t("domains.reset"), value: null } : undefined}
      onClose={onClose}
    >
      {moved ? (
        <p className="text-sm text-secondary">
          {t("domains.moved", moved.sslip ?? "", addressOf(setting.records))}
        </p>
      ) : null}
      {generated ? <OwnOrGenerated generated={generated} own={own} onChange={setPicked} /> : null}
      {own ? (
        <OwnDomains
          setting={setting}
          rows={rows}
          setRows={setRows}
          checking={checking}
          onCheck={onCheck}
        />
      ) : null}
    </SaveDrawer>
  )
}

function OwnOrGenerated({
  generated,
  own,
  onChange,
}: {
  generated: string
  own: boolean
  onChange: (own: boolean) => void
}) {
  const t = useT()
  return (
    <RadioGroup
      aria-label={t("clusterSettings.host")}
      value={own ? "own" : "generated"}
      onValueChange={(next) => onChange(next === "own")}
    >
      <RadioOption
        value="own"
        label={t("clusterSettings.host.own")}
        description={t("clusterSettings.host.ownHint")}
      />
      <RadioOption
        value="generated"
        label={t("clusterSettings.host.auto")}
        description={t("clusterSettings.host.autoHint", generated)}
      />
    </RadioGroup>
  )
}

/** The address a new generated name carries: the first A or AAAA value. */
const addressOf = (records: Schemas.DnsRecord[]) =>
  records.find((r) => r.type === "A" || r.type === "AAAA")?.value ?? ""

function OwnDomains({
  setting,
  rows,
  setRows,
  checking,
  onCheck,
}: {
  setting: Setting
  rows: DomainRow[]
  setRows: Dispatch<SetStateAction<DomainRow[]>>
  checking: boolean
  onCheck: () => void
}) {
  const t = useT()
  return (
    <>
      {rows.map((row, index) => (
        <OwnDomain
          key={row.id}
          setting={setting}
          name={row.name}
          index={index}
          only={rows.length === 1}
          checking={checking}
          onCheck={onCheck}
          onChange={(name) =>
            setRows((list) => list.map((r) => (r.id === row.id ? { ...r, name } : r)))
          }
          remove={
            <RemoveRowButton
              label={t("domains.remove", row.name || String(index + 1))}
              index={index}
              setRows={setRows}
            />
          }
        />
      ))}
      <div>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          onClick={() => setRows((list) => [...list, newRow()])}
        >
          <PlusIcon aria-hidden="true" data-icon="inline-start" />
          {t("clusterSettings.host.another")}
        </Button>
      </div>
    </>
  )
}

function OwnDomain({
  setting,
  name,
  index,
  only,
  checking,
  onCheck,
  onChange,
  remove,
}: {
  setting: Setting
  name: string
  index: number
  only: boolean
  checking: boolean
  onCheck: () => void
  onChange: (name: string) => void
  remove: ReactNode
}) {
  const t = useT()
  const typed = cleanDomain(name)
  const valid = isDomain(typed)
  // Half a name is not wrong yet; the dot in it says that the person sees it as whole.
  const wrong = typed.includes(".") && !valid
  return (
    <div className="flex flex-col gap-3">
      <FormField
        label={only ? t("clusterSettings.host.domain") : <NumberedDomain index={index} />}
        hint={valid && index === 0 ? t("clusterSettings.host.example", typed) : undefined}
        errors={wrong ? [t("clusterSettings.host.invalid")] : []}
      >
        <span className="flex items-center gap-2">
          <Input
            mono
            value={name}
            placeholder="apps.example.com"
            autoComplete="off"
            spellCheck={false}
            className="min-w-0 flex-1"
            onChange={(event) => onChange(event.target.value)}
          />
          {only ? null : remove}
        </span>
      </FormField>
      {valid ? (
        <DomainDns
          name={typed}
          check={setting.suffixes.find((s) => s.name === typed)}
          records={setting.records}
          checking={checking}
          onCheck={onCheck}
        />
      ) : null}
    </div>
  )
}

/** One of several domains. The first is the one that new services start with. */
function NumberedDomain({ index }: { index: number }) {
  const t = useT()
  return (
    <span className="flex items-center gap-2">
      {t("domains.suffix", index + 1)}
      {index === 0 ? (
        <Badge size="sm" variant="outline">
          {t("domains.default")}
        </Badge>
      ) : null}
    </span>
  )
}

function checkText(t: Translate, check: Suffix): string {
  if (check.dns === "elsewhere")
    return t("domain.dns.elsewhere", t("common.list", check.resolved ?? []))
  if (check.sslip && check.dns === "pointsHere") return t("domains.state.sslip")
  return t(`domains.state.${check.dns}`)
}

/** The record a domain needs, and whether it is there. A domain not saved yet has no check. */
function DomainDns({
  name,
  check,
  records,
  checking,
  onCheck,
}: {
  name: string
  check?: Suffix
  records: Schemas.DnsRecord[]
  checking: boolean
  onCheck: () => void
}) {
  const t = useT()
  return (
    <div className="flex flex-col gap-3 text-sm">
      {isSslip(name) ? null : records.length > 0 ? (
        <>
          <p className="font-medium text-main">
            {t(
              check?.dns === "pointsHere"
                ? "clusterSettings.host.pointing"
                : "clusterSettings.host.record",
            )}
          </p>
          <Records records={recordsFor(`*.${name}`, records)} />
        </>
      ) : (
        <p className="text-secondary">{t("domain.askAdmin")}</p>
      )}
      {check ? (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
          <span className="flex min-w-0 flex-1 items-start gap-2 text-secondary" role="status">
            <span className="flex h-5 items-center">
              <StatusDot health={health[check.dns]} />
            </span>
            {checkText(t, check)}
          </span>
          <CheckAgain checking={checking} onCheck={onCheck} />
        </div>
      ) : (
        <p className="text-xs text-secondary">{t("clusterSettings.host.afterSave")}</p>
      )}
    </div>
  )
}
