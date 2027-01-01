import { useMutation, useQuery } from "@tanstack/react-query"
import { useState } from "react"
import { toast } from "sonner"
import StackIcon from "~icons/ph/stack"

import type { Schemas } from "@/api/client"
import { clusterNameQuery } from "@/api/queries/settings"
import { clusterQuery } from "@/api/queries/cluster"
import { refresh, setQueryData } from "@/api/query-client"
import { rules } from "@/api/rules"
import * as zeabur from "@/api/zeabur"
import { FormField } from "@/components/form-field"
import { useT } from "@/i18n"
import { Anchor, mayChange, SaveDrawer, useUnread } from "@/routes/cluster/setting-row"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Input } from "@zeabur-oss/design-system/components/input"

/** The name everyone sees, and the drawer that changes it. */
export function ClusterName() {
  const t = useT()
  const query = useQuery(clusterNameQuery)
  const cluster = useQuery(clusterQuery).data
  const unread = useUnread()(query)
  const [open, setOpen] = useState(false)
  const setting = query.data
  if (!cluster) return null
  const editable = setting && !unread && mayChange(setting)
  const hint =
    setting &&
    (!setting.storedIn
      ? t("clusterSettings.local")
      : t(editable ? "clusterSettings.name.seen" : "clusterSettings.readOnly"))
  return (
    <Anchor id="settings-cluster-name">
      <Card variant="list">
        <div className="flex items-center gap-4 p-4">
          <span className="flex size-10 shrink-0 items-center justify-center rounded-xl border border-main">
            <StackIcon aria-hidden="true" className="size-5 text-secondary" />
          </span>
          <div className="flex min-w-0 flex-1 flex-col gap-0.5">
            <span className="text-base font-semibold wrap-anywhere text-main" translate="no">
              {cluster.name}
            </span>
            <span className="text-xs text-secondary">{unread ?? hint}</span>
          </div>
          {editable ? (
            <Button
              variant="outline"
              size="sm"
              aria-label={t("projectSettings.editOf", t("settings.clusterName"))}
              onClick={() => setOpen(true)}
            >
              {t("projectSettings.edit")}
            </Button>
          ) : null}
        </div>
        {open && setting ? (
          <NameDrawer setting={setting} name={cluster.name} onClose={() => setOpen(false)} />
        ) : null}
      </Card>
    </Anchor>
  )
}

function NameDrawer({
  setting,
  name,
  onClose,
}: {
  setting: Schemas.ClusterNameSetting
  name: string
  onClose: () => void
}) {
  const t = useT()
  const [draft, setDraft] = useState(name)
  const save = useMutation({
    mutationFn: async (next: string | null) => await zeabur.setClusterName({ name: next }),
    onSuccess: (next) => {
      setQueryData(clusterNameQuery, next)
      void refresh(clusterQuery, true)
      toast.success(t("settings.storeSaved"))
    },
  })
  return (
    <SaveDrawer
      title={t("settings.clusterName")}
      value={draft.trim() || undefined}
      save={save}
      reset={setting.name ? { label: t("settings.clusterNameReset"), value: null } : undefined}
      onClose={onClose}
    >
      <FormField label={t("settings.clusterNameLabel")} hint={t("clusterSettings.name.hint")}>
        <Input
          value={draft}
          translate="no"
          autoComplete="off"
          maxLength={rules["ClusterNameChange.name"].maxLength}
          onChange={(event) => setDraft(event.target.value)}
        />
      </FormField>
    </SaveDrawer>
  )
}
