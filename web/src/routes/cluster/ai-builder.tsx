// Cluster → Settings → Write Dockerfiles with AI: who writes them, and which projects can use it.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import DotsThreeIcon from "~icons/ph/dots-three"
import TrashIcon from "~icons/ph/trash"

import { aiBuilderQuery } from "@/api/ai-builder"
import type { Schemas } from "@/api/client"
import { AiBuilderForm } from "@/components/ai-builder/form"
import { RemoveAiBuilder } from "@/components/ai-builder/removal"
import { GroupRow } from "@/components/group"
import { useProjectTitle } from "@/components/members/access"
import { SettingsGroup } from "@/components/setting-rows"
import { StatusDot } from "@/components/status"
import { useI18n, useT, type Locale, type Translate } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { ownSignIn, providerName, refusedKeys, type AiSettings } from "@/model/ai-builder"
import { Anchor, SettingLine, useUnread } from "@/routes/cluster/setting-row"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"

/** `builder`: the cluster has Zeabur Builder, which a refused read does not tell. */
export function AiBuilderSettings({ builder }: { builder: boolean }) {
  const t = useT()
  const query = useQuery(aiBuilderQuery)
  const refused = useUnread()({ error: query.error })
  const data = query.data
  const unread = refused ?? (data?.error ? t("clusterSettings.unread") : undefined)
  if (data ? data.installed === false : !(unread && builder)) return null
  return (
    <Anchor id="ai-builder">
      <SettingsGroup title={t("aiBuilder.title")}>
        {!data || unread ? <SettingLine title="AI" now={unread} /> : <Row settings={data} />}
      </SettingsGroup>
    </Anchor>
  )
}

interface Said {
  title: string
  now: string
  health?: Schemas.Health
  /** The button's words, when not "Edit". */
  button?: string
}

/** Another tool's settings cannot be changed here either. */
const beingRemoved = ({ canChange, canRemove, managedBy }: AiSettings) =>
  canRemove && !canChange && !managedBy

/** What is true now, in the row's two lines. */
function say(
  t: Translate,
  locale: Locale,
  settings: AiSettings,
  title: (project: string) => string,
): Said {
  const { agent, exists, keysLeft } = settings
  if (!exists) {
    const left = keysLeft.length > 0
    return {
      title: t("aiBuilder.none"),
      now: left
        ? t("aiBuilder.keysLeft", t("common.list", keysLeft.map(title)))
        : t("aiBuilder.noneHint"),
      health: left ? "warn" : undefined,
      button: t("aiBuilder.setUp"),
    }
  }
  const name = agent?.provider ? providerName(agent.provider) : t("aiBuilder.title")
  if (beingRemoved(settings))
    return { title: name, now: t("aiBuilder.removing"), health: "progress" }
  if (!agent?.model) return { title: name, now: t("aiBuilder.otherShape") }
  return { title: name, ...sayAgent(t, locale, settings, agent.model, title) }
}

function sayAgent(
  t: Translate,
  locale: Locale,
  settings: AiSettings,
  model: string,
  title: (project: string) => string,
): Omit<Said, "title"> {
  const refused = refusedKeys(settings)
  if (refused)
    return {
      now: t(
        "aiBuilder.refusedNow",
        t("common.list", refused.projects.map(title)),
        formatAgo(refused.at, locale),
      ),
      health: "warn",
      button: t("aiBuilder.replaceKey"),
    }
  if (settings.modelUnknownAt)
    return {
      now: t("aiBuilder.modelUnknownNow", model, formatAgo(settings.modelUnknownAt, locale)),
      health: "warn",
      button: t("aiBuilder.changeModel"),
    }
  if (settings.managedBy) return { now: t("aiBuilder.managed", model, settings.managedBy) }
  const own = ownSignIn(settings)
  if (own)
    return {
      now:
        own.type === "secret"
          ? t("aiBuilder.secretNow", model, own.name)
          : t("aiBuilder.identityNow", model),
    }
  const count = (state: Schemas.AiState) =>
    settings.projects.filter((p) => p.state === state).length
  const on = count("on")
  if (on > 0) return { now: t("aiBuilder.canUse", model, on) }
  if (count("unknown") > 0) return { now: t("aiBuilder.unchecked", model) }
  return { now: t("aiBuilder.noProject", model), button: t("githubApp.choose") }
}

/** The buttons the person may use. */
const buttons = ({ managedBy, canChange, canRemove, exists, keysLeft }: AiSettings) => ({
  edit: canChange && !managedBy,
  remove: canRemove && (!!exists || keysLeft.length > 0) && !managedBy,
})

function Row({ settings }: { settings: AiSettings }) {
  const t = useT()
  const { locale } = useI18n()
  const project = useProjectTitle()
  const [open, setOpen] = useState<"form" | "remove">()
  const close = () => setOpen(undefined)
  const { title, now, health, button } = say(t, locale, settings, project)
  const { edit, remove } = buttons(settings)
  return (
    <GroupRow
      title={title}
      sub={<span className="wrap-anywhere">{now}</span>}
      lead={health ? <StatusDot health={health} /> : undefined}
    >
      {edit ? (
        <Button
          variant="outline"
          size="sm"
          aria-label={button ? undefined : t("projectSettings.editOf", title)}
          onClick={() => setOpen("form")}
        >
          {button ?? t("projectSettings.edit")}
        </Button>
      ) : null}
      {remove ? (
        <Menu>
          <MenuTrigger
            render={<Button variant="ghost" size="icon-sm" aria-label={t("service.more")} />}
          >
            <DotsThreeIcon aria-hidden="true" />
          </MenuTrigger>
          <MenuContent align="end">
            <MenuItem onClick={() => setOpen("remove")}>
              <TrashIcon aria-hidden="true" />
              {t("aiBuilder.remove")}
            </MenuItem>
          </MenuContent>
        </Menu>
      ) : null}
      {open === "form" ? <AiBuilderForm settings={settings} onClose={close} /> : null}
      {open === "remove" ? <RemoveAiBuilder settings={settings} onClose={close} /> : null}
    </GroupRow>
  )
}
