import type { Schemas } from "@/api/client"
import { useOpenComponent } from "@/components/component-installs"
import { ReadOnlySettings, SettingButton, SettingRow } from "@/components/setting-rows"
import { useT } from "@/i18n"

/** A setting that needs Keel, in a cluster without it: what is missing, and its install. */
export function KeelRow({
  label,
  container,
  missing,
  unavailable,
  install,
}: {
  label: string
  container?: string
  missing: string
  /** Said when this cluster cannot run Keel. */
  unavailable: string
  install?: Schemas.ComponentRef
}) {
  const t = useT()
  const open = useOpenComponent()
  return (
    <ReadOnlySettings value={false}>
      <SettingRow label={label} container={container} hint={install ? missing : unavailable}>
        {install ? (
          <SettingButton onClick={() => open(install.id)}>
            {t("installer.installTitle", install.name)}
          </SettingButton>
        ) : null}
      </SettingRow>
    </ReadOnlySettings>
  )
}
