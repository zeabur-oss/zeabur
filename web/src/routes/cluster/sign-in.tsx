// How the cluster's administrators sign in, which Zeabur Identity keeps.
import { Section } from "@zeabur-oss/design-system/components/section"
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
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { signInChange } from "@/model/sign-in"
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
  const now = () => {
    if (!setting) return undefined
    const idle = t(`settings.teams.${setting.teams}`)
    switch (setting.adminSignIn) {
      case "device-bound-passkey":
        return t("clusterSettings.admins.keys")
      case "passkey":
        return t("clusterSettings.admins.passkey", idle)
      case "any":
        return t("clusterSettings.admins.any", idle)
      case "two-factor":
        return t(`clusterSettings.admins.${setting.teams}`)
    }
  }
  return (
    <Section title={t("clusterSettings.signIn")}>
      <Card>
        <SettingLine
          id="settings-sign-in"
          title={t("clusterSettings.admins")}
          now={unread ?? now()}
          drawer={
            setting && !unread && mayChange(setting)
              ? (close) => <SignInDrawer setting={setting} onClose={close} />
              : undefined
          }
        />
      </Card>
    </Section>
  )
}

function SignInDrawer({ setting, onClose }: { setting: Setting; onClose: () => void }) {
  const t = useT()
  const [chose, setChose] = useState<Schemas.SignInChange>({})
  const teams = chose.teams ?? setting.teams
  const keys = (chose.adminSignIn ?? setting.adminSignIn) === "device-bound-passkey"
  const save = useMutation({
    mutationFn: async (body: Schemas.SignInChange) => await zeabur.setSignInSetting(body),
    onSuccess: (next) => {
      setQueryData(signInSettingQuery, next)
      toast.success(t("settings.storeSaved"))
    },
  })
  // Turning it on needs a passkey of your own that counts, or you could not sign in again.
  const locksOut =
    keys && setting.adminSignIn !== "device-bound-passkey" && !setting.deviceBoundPasskey
  return (
    <SaveDrawer
      title={t("clusterSettings.admins")}
      value={locksOut ? undefined : signInChange(setting, chose)}
      save={save}
      note={t("clusterSettings.admins.when")}
      onClose={onClose}
    >
      <IdleTime
        teams={keys ? "multiple" : teams}
        fixed={keys}
        onChange={(teams) => setChose({ ...chose, teams })}
      />
      <Card>
        <CardRow
          label={t("clusterSettings.keysOnly")}
          description={t("clusterSettings.keysOnly.hint")}
        >
          <Switch
            aria-label={t("clusterSettings.keysOnly")}
            checked={keys}
            onCheckedChange={(on) =>
              setChose({ ...chose, adminSignIn: on ? "device-bound-passkey" : "two-factor" })
            }
          />
        </CardRow>
        {keys ? null : <KeptNote setting={setting} />}
      </Card>
      {locksOut ? <NoKeyYet /> : null}
    </SaveDrawer>
  )
}

function IdleTime({
  teams,
  fixed,
  onChange,
}: {
  teams: Schemas.Teams
  fixed: boolean
  onChange: (next: Schemas.Teams) => void
}) {
  const t = useT()
  return (
    <FormField
      label={t("clusterSettings.idle")}
      hint={t(fixed ? "clusterSettings.idle.fixed" : "clusterSettings.idle.hint")}
    >
      <Select
        className="w-full"
        disabled={fixed}
        value={teams}
        onValueChange={(next) => onChange(next as Schemas.Teams)}
        items={(["single", "multiple"] as const).map((value) => ({
          value,
          label: t(`settings.teams.${value}`),
        }))}
      />
    </FormField>
  )
}

/** What the ConfigMap holds that the switch does not say. */
function KeptNote({ setting }: { setting: Setting }) {
  const t = useT()
  const kept = setting.adminSignIn
  if (kept !== "any" && kept !== "passkey") return null
  return (
    <CardRow
      label={t(`clusterSettings.byHand.${kept}`)}
      description={t("clusterSettings.byHand.stays")}
    />
  )
}

function NoKeyYet() {
  const t = useT()
  const url = useQuery(accountQuery).data?.manageSignInUrl
  const look = buttonVariants({ variant: "secondary" })
  return (
    <Card>
      <CardRow
        label={
          <span className="flex items-center gap-2">
            {<StatusDot health="warn" />}
            {t("clusterSettings.noKey")}
          </span>
        }
        description={t("clusterSettings.noKey.why")}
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
      </CardRow>
    </Card>
  )
}
