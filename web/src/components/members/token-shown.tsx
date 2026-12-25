// A token just issued, in the form the person will use it: a kubeconfig, or the parts of a request.
import { useRef, useState, type ReactNode, type Ref } from "react"
import DownloadSimpleIcon from "~icons/ph/download-simple"

import { Command, Segmented } from "@/components/bits"
import { CopyField } from "@/components/copy-field"
import { DocsLink } from "@/components/docs-link"
import { FormField, TrimmedInput } from "@/components/form-field"
import { useCopyFirst, type Step } from "@/components/members/frame"
import { useI18n, useT } from "@/i18n"
import { useCopied } from "@/lib/copy"
import { saveText } from "@/lib/download"
import { formatTime } from "@/lib/format"
import { serverOf, validAddress, withServer, type IssuedToken } from "@/model/api-tokens"
import { Button } from "@zeabur-oss/design-system/components/button"

/** What a drawer shows for a token just issued; nothing without one. */
export function useTokenShown(
  issued: IssuedToken | undefined,
  onDone: () => void,
): Step | undefined {
  const t = useT()
  const { onCopied, onClose, footer } = useCopyFirst(t("apiTokens.shown.notCopied"), onDone)
  if (!issued) return undefined
  return {
    title: t("apiTokens.shownTitle", issued.name),
    onClose,
    body: <Shown issued={issued} onCopied={onCopied} />,
    footer,
  }
}

type Way = "kubeconfig" | "request"

function Shown({ issued, onCopied }: { issued: IssuedToken; onCopied: () => void }) {
  const t = useT()
  const { locale } = useI18n()
  const [way, setWay] = useState<Way>("kubeconfig")
  const [typed, setTyped] = useState("")
  const [asked, setAsked] = useState(false)
  const field = useRef<HTMLInputElement>(null)
  const known = serverOf(issued.kubeconfig)
  const incomplete = !known && !validAddress(typed)
  const askAddress = () => {
    setAsked(true)
    field.current?.focus()
  }
  return (
    <div className="flex flex-col gap-5 text-sm">
      <div className="flex flex-col gap-1">
        <p>{t("apiTokens.shown.lead")}</p>
        <p className="type-meta text-secondary">
          {t("common.sentences", [
            t("apiTokens.expires", formatTime(issued.expiresAt, locale)),
            issued.recorded ? undefined : t("apiTokens.shown.notRecorded"),
          ])}
        </p>
      </div>
      <div>
        <Segmented
          label={t("apiTokens.shown.way")}
          value={way}
          onChange={setWay}
          options={[
            { value: "kubeconfig", label: t("apiTokens.shown.kubectl") },
            { value: "request", label: t("apiTokens.shown.request") },
          ]}
        />
      </div>
      {known ? null : <Address ref={field} value={typed} onValue={setTyped} needed={asked} />}
      {way === "kubeconfig" ? (
        <KubeconfigShown
          name={issued.name}
          kubeconfig={known || !typed ? issued.kubeconfig : withServer(issued.kubeconfig, typed)}
          onIncomplete={incomplete ? askAddress : undefined}
          onCopied={onCopied}
        />
      ) : (
        <RequestShown issued={issued} address={known} onCopied={onCopied} />
      )}
      <DocsLink page="reference/api-tokens">{t("apiTokens.docs")}</DocsLink>
    </div>
  )
}

/** Asks for the address, which Zeabur knows only when an administrator has set it. */
function Address({
  ref,
  value,
  onValue,
  needed,
}: {
  ref: Ref<HTMLInputElement>
  value: string
  onValue: (value: string) => void
  /** Whether a kubeconfig without it was asked for. */
  needed: boolean
}) {
  const t = useT()
  const problem = value ? "addressProblem" : needed ? "addressNeeded" : undefined
  return (
    <FormField
      label={t("apiTokens.shown.address")}
      hint={t("apiTokens.shown.addressHint")}
      errors={problem && !validAddress(value) ? [t(`apiTokens.shown.${problem}`)] : []}
    >
      <TrimmedInput
        ref={ref}
        size="sm"
        mono
        value={value}
        autoComplete="off"
        spellCheck={false}
        placeholder="https://203.0.113.10:6443"
        onValue={onValue}
      />
    </FormField>
  )
}

function KubeconfigShown({
  name,
  kubeconfig,
  onIncomplete,
  onCopied,
}: {
  name: string
  kubeconfig: string
  /** Runs in place of a copy or a download while the kubeconfig has no address. */
  onIncomplete?: () => void
  onCopied: () => void
}) {
  const t = useT()
  const { copied, copy } = useCopied()
  return (
    <div className="flex flex-col gap-3">
      <pre
        role="region"
        // It scrolls, so the keyboard must reach it.
        tabIndex={0}
        aria-label={t("apiTokens.shown.kubeconfig")}
        className="max-h-80 overflow-auto rounded-lg border bg-muted/30 p-3 font-mono text-xs leading-5"
        translate="no"
      >
        {kubeconfig}
      </pre>
      <div className="flex flex-wrap gap-2">
        <Button size="sm" onClick={onIncomplete ?? (() => void copy(kubeconfig, onCopied))}>
          {t(copied ? "common.copied" : "apiTokens.shown.copyKubeconfig")}
        </Button>
        <Button
          size="sm"
          variant="outline"
          onClick={
            onIncomplete ??
            (() => {
              saveText(`${name}.yaml`, kubeconfig)
              onCopied()
            })
          }
        >
          <DownloadSimpleIcon aria-hidden="true" data-icon="inline-start" />
          {t("apiTokens.shown.download")}
        </Button>
      </div>
    </div>
  )
}

function RequestShown({
  issued,
  address,
  onCopied,
}: {
  issued: IssuedToken
  /** Nothing when it is not known, and asked for above. */
  address: string
  onCopied: () => void
}) {
  const t = useT()
  return (
    <div className="flex flex-col gap-5">
      {address ? (
        <Part label={t("apiTokens.shown.address")}>
          <CopyField value={address} label={t("apiTokens.shown.copyAddress")} />
        </Part>
      ) : null}
      <Part label={t("apiTokens.shown.token")}>
        <CopyField value={issued.token} label={t("apiTokens.shown.copy")} onCopy={onCopied} />
      </Part>
      {issued.ca ? (
        <Part label={t("apiTokens.shown.ca")}>
          <Command text={issued.ca} />
        </Part>
      ) : null}
    </div>
  )
}

function Part({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <h3 className="font-medium">{label}</h3>
      {children}
    </div>
  )
}
