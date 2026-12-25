import { useMutation } from "@tanstack/react-query"

import { createSetupLink, refreshMembers, type SetupLink } from "@/api/members"
import { CopyField } from "@/components/copy-field"
import { StepDrawer, useCopyFirst, type Step } from "@/components/members/frame"
import { useI18n, useT } from "@/i18n"
import { formatTime } from "@/lib/format"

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
  const { onCopied, onClose, footer } = useCopyFirst(t("link.notCopied"), onDone)
  if (!link) return undefined
  return {
    title: t("link.title", name),
    onClose,
    body: (
      <div className="flex flex-col gap-4 text-sm">
        <CopyField value={link.url} label={t("link.copy")} onCopy={onCopied} />
        <ul className="flex list-disc flex-col gap-2 pl-5 marker:text-tertiary">
          <li>{t("link.send", name)}</li>
          <li>{t("link.expires", formatTime(link.expiresAt, locale))}</li>
          <li>{t("link.anyone", name)}</li>
        </ul>
      </div>
    ),
    footer,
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
