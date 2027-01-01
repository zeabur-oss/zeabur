// Where the usage history is read from.
import { useMutation, useQuery } from "@tanstack/react-query"
import { useState } from "react"
import { toast } from "sonner"

import type { Schemas } from "@/api/client"
import { metricsStoreQuery } from "@/api/queries/settings"
import { refreshHistories, setQueryData } from "@/api/query-client"
import * as zeabur from "@/api/zeabur"
import { FormField } from "@/components/form-field"
import { StatusDot } from "@/components/status"
import { useT, type Translate } from "@/i18n"
import { providerState } from "@/lib/status"
import { mayChange, SaveDrawer, SettingLine, useUnread } from "@/routes/cluster/setting-row"
import { Input } from "@zeabur-oss/design-system/components/input"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

type Setting = Schemas.MetricsStoreSetting

/** Where the history comes from, or why there is none. */
function stateOf(
  t: Translate,
  { service, source, error }: Setting,
): { text: string; health?: Schemas.Health } {
  const state = providerState(error)
  const chosen = source === "setting"
  if (state === "failed")
    return { health: "fail", text: t("clusterSettings.store.failed", service) }
  if (state === "not-installed")
    return chosen
      ? { health: "warn", text: t("clusterSettings.store.missing", service) }
      : { text: t("clusterSettings.store.notInstalled") }
  return { text: chosen ? service : t("clusterSettings.store.default") }
}

export function MetricsStoreRow() {
  const t = useT()
  const query = useQuery(metricsStoreQuery)
  const unread = useUnread()(query)
  const setting = query.data
  if (!setting && !unread) return null
  const now: { text?: string; health?: Schemas.Health } =
    setting && !unread ? stateOf(t, setting) : { text: unread }
  return (
    <SettingLine
      id="settings-metrics-store"
      title={t("clusterSettings.store")}
      now={now.text}
      health={now.health}
      drawer={
        setting && !unread && mayChange(setting)
          ? (close) => <StoreDrawer setting={setting} onClose={close} />
          : undefined
      }
    />
  )
}

function StoreDrawer({ setting, onClose }: { setting: Setting; onClose: () => void }) {
  const t = useT()
  const [own, setOwn] = useState(setting.source === "setting")
  const [service, setService] = useState(own ? setting.service : "")
  const save = useMutation({
    mutationFn: async (next: string | null) => await zeabur.setMetricsStore({ service: next }),
    onSuccess: (next) => {
      setQueryData(metricsStoreQuery, next)
      // Every history was read from the store this replaces.
      void refreshHistories()
      toast.success(t("settings.storeSaved"))
    },
  })
  const { error } = setting
  return (
    <SaveDrawer
      title={t("clusterSettings.store")}
      value={own ? service.trim() || undefined : null}
      save={save}
      onClose={onClose}
    >
      {providerState(error) === "failed" ? (
        <p className="flex min-w-0 items-start gap-2 text-xs text-secondary">
          <span className="flex h-4 items-center">
            <StatusDot health="fail" />
          </span>
          <span className="min-w-0 wrap-anywhere" lang="en" translate="no">
            {error?.message}
          </span>
        </p>
      ) : null}
      <RadioGroup
        aria-label={t("clusterSettings.store")}
        value={own ? "own" : "default"}
        onValueChange={(next) => setOwn(next === "own")}
      >
        <RadioOption
          value="default"
          label={t("clusterSettings.store.default")}
          description={
            <span className="type-mono text-xs wrap-anywhere" translate="no">
              {setting.default}
            </span>
          }
        />
        <RadioOption
          value="own"
          label={t("clusterSettings.store.useOwn")}
          description={t("clusterSettings.store.useOwnHint")}
        />
      </RadioGroup>
      {own ? (
        <>
          <FormField
            label={t("clusterSettings.store.service")}
            hint={t("clusterSettings.store.serviceHint")}
          >
            <Input
              mono
              value={service}
              placeholder="monitoring/prometheus-operated:9090"
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => setService(event.target.value)}
            />
          </FormField>
          <p className="text-xs text-secondary">{t("clusterSettings.store.tenancy")}</p>
        </>
      ) : null}
    </SaveDrawer>
  )
}
