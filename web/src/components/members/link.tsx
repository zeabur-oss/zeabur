import { useMutation } from "@tanstack/react-query"
import { useState } from "react"

import { createSetupLink, refreshMembers, type SetupLink } from "@/api/members"
import { CopyField } from "@/components/copy-field"
import { StepDrawer, type Step } from "@/components/members/frame"
import { useI18n, useT } from "@/i18n"
import { formatTime } from "@/lib/format"
import { Button } from "@zeabur-oss/design-system/components/button"

/** Makes a link for a member; it ends their earlier ones. */
export function useNewLink(onLink: (link: SetupLink) => void) {
  return useMutation({
    mutationFn: (username: string) => createSetupLink(username, false),
    onSuccess: (link) => {
      refreshMembers()
      onLink(link)
    },
  })
}

/** What a drawer shows for a link just made. Only its hash is kept, so this is the one time it can
 * be copied: closing before that asks first, and only the button closes it then. */
export function useLinkShown(
  link: SetupLink | undefined,
  name: string,
  onDone: () => void,
): Step | undefined {
  const t = useT()
  const { locale } = useI18n()
  const [copied, setCopied] = useState(false)
  const [asking, setAsking] = useState(false)
  const done = () => {
    setCopied(false)
    setAsking(false)
    onDone()
  }
  const unsaved = asking && !copied
  const onClose = () => (copied ? done() : setAsking(true))
  if (!link) return undefined
  return {
    title: t("link.title", name),
    onClose,
    body: (
      <div className="flex flex-col gap-4 text-sm">
        <CopyField value={link.url} label={t("link.copy")} onCopy={() => setCopied(true)} />
        <ul className="flex list-disc flex-col gap-2 pl-5 marker:text-tertiary">
          <li>{t("link.send", name)}</li>
          <li>{t("link.expires", formatTime(link.expiresAt, locale))}</li>
          <li>{t("link.anyone", name)}</li>
        </ul>
      </div>
    ),
    footer: (
      <div className="flex w-full flex-wrap items-center justify-end gap-2">
        {unsaved ? (
          <p role="alert" className="mr-auto type-meta text-warn-strong">
            {t("link.notCopied")}
          </p>
        ) : null}
        <Button
          size="sm"
          variant={copied ? "default" : "outline"}
          onClick={unsaved ? done : onClose}
        >
          {t(unsaved ? "link.closeAnyway" : "link.done")}
        </Button>
      </div>
    ),
  }
}

/** A link made from the list, in a drawer of its own. */
export function LinkDrawer({
  link,
  name,
  onClose,
}: {
  link: SetupLink
  name: string
  onClose: () => void
}) {
  return <StepDrawer title={name} step={useLinkShown(link, name, onClose)} onClose={onClose} />
}
