// What a person enters in an app after it is connected or its secret is replaced.
import { CopyField } from "@/components/copy-field"
import { Value } from "@/components/members/app-form"
import { useCopyFirst, type Step } from "@/components/members/frame"
import type { Schemas } from "@/api/client"
import { useT } from "@/i18n"
import { Button } from "@zeabur-oss/design-system/components/button"

export interface ShownApp {
  title: string
  name: string
  credentials: Schemas.AppCredentials
}

/** What a drawer shows for an app just connected, or one with a new secret; nothing without. */
export function useAppShown(
  shown: ShownApp | undefined,
  issuer: string | undefined,
  onDone: () => void,
): Step | undefined {
  const t = useT()
  const { onCopied, onClose, footer } = useCopyFirst(t("apps.shown.notCopied"), onDone)
  if (!shown) return undefined
  const { title, name, credentials } = shown
  const { clientId, secret } = credentials
  return {
    title,
    // Without a secret there is nothing to lose by closing.
    onClose: secret ? onClose : undefined,
    body: (
      <div className="flex flex-col gap-5 text-sm">
        <p>
          {t("common.sentences", [
            t("apps.shown.lead", name),
            secret ? t("apps.shown.once") : undefined,
          ])}
        </p>
        <dl className="flex flex-col gap-5">
          <Connection issuer={issuer} clientId={clientId} />
          {secret ? (
            <Value label={t("apps.secret")}>
              <CopyField
                value={secret}
                label={t("apps.shown.copy", t("apps.secret"))}
                onCopy={onCopied}
              />
            </Value>
          ) : null}
        </dl>
      </div>
    ),
    footer: secret ? (
      footer
    ) : (
      <Button size="sm" onClick={onDone}>
        {t("link.done")}
      </Button>
    ),
  }
}

/** The values every app needs, each with a copy button. */
export function Connection({ issuer, clientId }: { issuer: string | undefined; clientId: string }) {
  const t = useT()
  return (
    <>
      {issuer ? (
        <Value label={t("apps.shown.issuer")}>
          <CopyField value={issuer} label={t("apps.shown.copy", t("apps.shown.issuer"))} />
        </Value>
      ) : null}
      <Value label={t("apps.shown.clientId")}>
        <CopyField value={clientId} label={t("apps.shown.copy", t("apps.shown.clientId"))} />
      </Value>
    </>
  )
}
