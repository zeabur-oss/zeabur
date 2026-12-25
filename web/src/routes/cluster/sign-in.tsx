// How the cluster's administrators sign in, which Zeabur Identity keeps.
import { useMutation, useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState } from "react"
import { toast } from "sonner"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"

import type { Schemas } from "@/api/client"
import { accountQuery } from "@/api/members"
import { setQueryData, signInSettingQuery } from "@/api/queries"
import * as zeabur from "@/api/zeabur"
import { FormField } from "@/components/form-field"
import { GroupRow } from "@/components/group"
import { SettingsGroup } from "@/components/setting-rows"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { mayChange, SaveDrawer, SettingLine, useUnread } from "@/routes/cluster/setting-row"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card, CardRow } from "@zeabur-oss/design-system/components/card"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Switch } from "@zeabur-oss/design-system/components/switch"

type Setting = Schemas.SignInSetting

export function SignIn() {
  const t = useT()
  const query = useQuery(signInSettingQuery)
  const unread = useUnread()(query)
  const setting = query.data
  if (!setting && !unread) return null
  return (
    <SettingsGroup title={t("clusterSettings.signIn")}>
      <SettingLine
        id="settings-sign-in"
        title={t("clusterSettings.admins")}
        now={
          unread ??
          t(`clusterSettings.admins.${setting?.adminAal3 ? "keys" : (setting?.teams ?? "single")}`)
        }
        drawer={
          setting && !unread && mayChange(setting)
            ? (close) => <SignInDrawer setting={setting} onClose={close} />
            : undefined
        }
      />
    </SettingsGroup>
  )
}

function SignInDrawer({ setting, onClose }: { setting: Setting; onClose: () => void }) {
  const t = useT()
  const [teams, setTeams] = useState(setting.teams)
  const [keys, setKeys] = useState(setting.adminAal3)
  const save = useMutation({
    mutationFn: async (body: Schemas.SignInChange) => await zeabur.setSignInSetting(body),
    onSuccess: (next) => {
      setQueryData(signInSettingQuery, next)
      toast.success(t("settings.storeSaved"))
    },
  })
  // Turning it on needs a passkey of your own that counts, or you could not sign in again.
  const locksOut = keys && !setting.adminAal3 && !setting.deviceBoundPasskey
  return (
    <SaveDrawer
      title={t("clusterSettings.admins")}
      value={locksOut ? undefined : { teams, adminAal3: keys }}
      save={save}
      note={t("clusterSettings.admins.when")}
      onClose={onClose}
    >
      <FormField
        label={t("clusterSettings.idle")}
        hint={t(keys ? "clusterSettings.idle.fixed" : "clusterSettings.idle.hint")}
      >
        <Select
          className="w-full"
          disabled={keys}
          value={keys ? "multiple" : teams}
          onValueChange={(next) => setTeams(next as Schemas.Teams)}
          items={(["single", "multiple"] as const).map((value) => ({
            value,
            label: t(`settings.teams.${value}`),
          }))}
        />
      </FormField>
      <Card variant="list">
        <CardRow
          label={t("clusterSettings.keysOnly")}
          description={t("clusterSettings.keysOnly.hint")}
        >
          <Switch
            aria-label={t("clusterSettings.keysOnly")}
            checked={keys}
            onCheckedChange={setKeys}
          />
        </CardRow>
      </Card>
      {locksOut ? <NoKeyYet /> : null}
    </SaveDrawer>
  )
}

function NoKeyYet() {
  const t = useT()
  const url = useQuery(accountQuery).data?.manageSignInUrl
  const look = buttonVariants({ size: "sm", variant: "outline" })
  return (
    <Card variant="list">
      <GroupRow
        title={t("clusterSettings.noKey")}
        sub={t("clusterSettings.noKey.why")}
        lead={<StatusDot health="warn" />}
      >
        {url ? (
          <a href={url} target="_blank" rel="noreferrer" className={look}>
            {t("clusterSettings.noKey.add")}
            <ArrowSquareOutIcon aria-hidden="true" data-icon="inline-end" />
            <span className="sr-only">{t("common.newTab")}</span>
          </a>
        ) : (
          <Link to="/settings" className={look}>
            {t("clusterSettings.noKey.add")}
          </Link>
        )}
      </GroupRow>
    </Card>
  )
}
