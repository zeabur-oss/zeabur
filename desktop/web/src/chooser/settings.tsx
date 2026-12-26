import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import { invoke } from "@tauri-apps/api/core"
import { listen } from "@tauri-apps/api/event"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogHeader,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"
import { Field, FieldDescription, FieldLabel } from "@zeabur-oss/design-system/components/field"
import { Select } from "@zeabur-oss/design-system/components/select"
import { useEffect, useState } from "react"
import GearSixIcon from "~icons/ph/gear-six"

import { useI18n } from "@/i18n"

import { LanguageSelect } from "./language"

/** `Terminals` in desktop/src/terminal.rs. */
interface Terminals {
  chosen: string | null
  apps: { id: string; name: string; missing: boolean }[]
}

const terminalsKey = ["terminals"]
/** The select's value for the system's default; no app has this id. */
const systemDefault = "default"

function TerminalField({ terminals }: { terminals: Terminals }) {
  const { t } = useI18n()
  const queryClient = useQueryClient()
  const choose = useMutation({
    mutationFn: (id: string | null) => invoke<void>("choose_terminal", { id }),
    onSettled: () => queryClient.invalidateQueries({ queryKey: terminalsKey }),
  })
  const missing = terminals.apps.find((app) => app.missing)
  return (
    <Field>
      <FieldLabel htmlFor="terminal">{t("desktop.settings.terminal")}</FieldLabel>
      <Select
        id="terminal"
        items={[
          { value: systemDefault, label: t("desktop.settings.systemDefault") },
          ...terminals.apps.map((app) => ({ value: app.id, label: app.name })),
        ]}
        value={terminals.chosen ?? systemDefault}
        disabled={choose.isPending}
        onValueChange={(id) => choose.mutate(id === systemDefault ? null : id)}
      />
      <FieldDescription>
        {missing ? t("desktop.settings.missing", missing.name) : t("desktop.settings.terminalBody")}
      </FieldDescription>
      {choose.isError ? (
        <p role="alert" className="type-meta text-fail-strong">
          {t("desktop.settings.failed")}
        </p>
      ) : null}
    </Field>
  )
}

/** The app's settings. Windows chooses the terminal app itself, so only the language is left. */
export function SettingsButton() {
  const { t } = useI18n()
  const queryClient = useQueryClient()
  const [open, setOpen] = useState(false)
  const { data: terminals } = useQuery({
    queryKey: terminalsKey,
    queryFn: () => invoke<Terminals>("terminals"),
  })

  useEffect(() => {
    // The menu's Settings: the request waits in the app until the chooser takes it.
    const openIfAsked = async () => {
      if (await invoke<boolean>("take_settings_request")) setOpen(true)
    }
    void openIfAsked()
    const unlisten = listen("open-settings", () => void openIfAsked())
    return () => {
      void unlisten.then((stop) => stop())
    }
  }, [])

  function show(next: boolean) {
    // An app can be installed while this window is open.
    if (next) void queryClient.invalidateQueries({ queryKey: terminalsKey })
    setOpen(next)
  }

  return (
    <>
      <Button variant="muted" size="sm" onClick={() => show(true)}>
        <GearSixIcon aria-hidden="true" />
        {t("desktop.settings.title")}
      </Button>
      <Dialog open={open} onOpenChange={show}>
        <DialogContent>
          <DialogHeader closeLabel={t("desktop.update.close")}>
            <DialogTitle>{t("desktop.settings.title")}</DialogTitle>
          </DialogHeader>
          <DialogBody>
            <div className="grid gap-5">
              <Field>
                <FieldLabel htmlFor="language">{t("desktop.language")}</FieldLabel>
                <LanguageSelect id="language" />
              </Field>
              {terminals && terminals.apps.length > 0 ? (
                <TerminalField terminals={terminals} />
              ) : null}
            </div>
          </DialogBody>
        </DialogContent>
      </Dialog>
    </>
  )
}
