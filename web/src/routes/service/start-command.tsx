import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { imageCommandQuery, objectQuery, type ObjectAddress } from "@/api/queries"
import { saidEdit, useHold } from "@/components/plan/draft"
import { useEdit } from "@/components/plan/use-edit"
import { StartFields } from "@/components/start-fields"
import { SettingButton, SettingDrawer, SettingRow, useReadOnly } from "@/components/setting-rows"
import { useT, type Translate } from "@/i18n"
import { addressOf } from "@/lib/objects"
import { joinContainerWords } from "@/lib/shell-words"
import { cn } from "@/lib/utils"
import { imageSettings } from "@/model/image-settings"
import type { Service } from "@/model/service"
import {
  briefStart,
  noCommand,
  sameStart,
  startCommand,
  startText,
  startWords,
  startInvalid,
  type StartText,
} from "@/model/start-command"
import { Button } from "@zeabur-oss/design-system/components/button"

type Props = { project: string; service: Service }

/** What the service's first container runs. */
export function StartCommandRow({ project, service }: Props) {
  const address = addressOf(service.kind, service.name)
  const containers = service.containers.filter((c) => !c.init)
  const [container] = containers
  return address && container ? (
    <StartCommandSetting
      project={project}
      service={service}
      address={address}
      container={container}
      named={containers.length > 1}
    />
  ) : null
}

/** The command as the bar of pending changes says it. */
export const startSaid = (t: Translate, text: StartText) => {
  const command = startCommand(text)
  return command ? briefStart(command, 30) : t("start.own")
}

function StartCommandSetting({
  project,
  service,
  address,
  container,
  named,
}: Props & { address: ObjectAddress; container: Schemas.Container; named: boolean }) {
  const t = useT()
  const readOnly = useReadOnly()
  const [open, setOpen] = useState(false)
  const { before, value, set, applied } = useEdit(startText(container.startCommand))
  const own = useOwnCommand(project, service.kind, address, container.image, open)
  const workload = { kind: service.kind, name: service.name }
  useHold(
    "start-command",
    readOnly || sameStart(before, value)
      ? undefined
      : {
          changes: [
            { op: "startCommand", workload, container: container.name, set: startCommand(value) },
          ],
          said: [saidEdit(t("start.title"), startSaid(t, before), startSaid(t, value))],
          scope: { ops: ["startCommand"], workload },
          applied,
        },
  )
  return (
    <SettingRow
      label={t("start.title")}
      container={named ? container.name : undefined}
      hint={<StartWords command={startCommand(value)} />}
    >
      <SettingButton
        label={`${t("common.edit")} ${t("start.title")}`}
        onClick={() => setOpen(true)}
      >
        {t("common.edit")}
      </SettingButton>
      {open ? (
        <SettingDrawer
          title={t("start.title")}
          initial={value}
          invalid={startInvalid}
          onSave={set}
          onClose={() => setOpen(false)}
        >
          {(typed, set, tried) => (
            <>
              <StartFields value={typed} set={set} tried={tried} program={own?.entrypoint} />
              <OwnCommand
                own={own}
                used={!startCommand(typed) && !startInvalid(typed)}
                onUse={() => set(noCommand)}
              />
            </>
          )}
        </SettingDrawer>
      ) : null}
    </SettingRow>
  )
}

type Own = Pick<Schemas.ImageInspection, "entrypoint" | "cmd">

/** The image's own command, once `enabled` asks its registry; nothing when Zeabur can't read it. */
function useOwnCommand(
  project: string,
  kind: string,
  address: ObjectAddress,
  image: string | null | undefined,
  enabled: boolean,
): Own | undefined {
  const object = useQuery({ ...objectQuery(project, address), enabled })
  const secrets = object.data ? imageSettings(object.data.yaml, kind)?.secrets : undefined
  const read = useQuery({
    ...imageCommandQuery(project, image ?? "", secrets ?? []),
    enabled: enabled && !!image && !object.isPending,
  }).data
  return read && read.entrypoint.length + read.cmd.length > 0 ? read : undefined
}

const ownWords = (own: Own) => joinContainerWords([...own.entrypoint, ...own.cmd])

function CommandText({ children, whole }: { children: string; whole?: boolean }) {
  return (
    <span
      className={cn("block type-mono wrap-anywhere whitespace-pre-wrap", !whole && "line-clamp-3")}
      translate="no"
    >
      {children}
    </span>
  )
}

/** The command, or the image's own, as a setting's row says it. */
export function StartWords({ command }: { command?: Schemas.StartCommand }) {
  const t = useT()
  const whole = useReadOnly()
  if (!command) return t("start.own")
  const argsOnly = command.type === "program" && !command.command?.length
  return (
    <>
      {argsOnly ? t("start.argsOnly") : null}
      <CommandText whole={whole}>{startWords(command).trimEnd()}</CommandText>
    </>
  )
}

/** The way back to the image's own command. */
function OwnCommand({ own, used, onUse }: { own?: Own; used: boolean; onUse: () => void }) {
  const t = useT()
  return (
    <div className="flex flex-col items-start gap-1.5 type-body text-secondary">
      {used ? (
        <p>{t("start.ownRuns")}</p>
      ) : (
        <Button type="button" variant="outline" size="sm" onClick={onUse}>
          {t("start.useOwn")}
        </Button>
      )}
      {own ? <CommandText whole>{ownWords(own)}</CommandText> : null}
    </div>
  )
}
