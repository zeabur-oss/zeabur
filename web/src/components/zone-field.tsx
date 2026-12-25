import { FormField } from "@/components/form-field"
import { useT } from "@/i18n"
import {
  Combobox,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxList,
} from "@zeabur-oss/design-system/components/combobox"

/** A time zone, chosen from the ones the browser knows. */
export function ZoneField({
  value,
  onChange,
}: {
  value: string
  onChange: (zone: string) => void
}) {
  const t = useT()
  const zones = [...new Set([value, "UTC", ...Intl.supportedValuesOf("timeZone")])]
  return (
    <FormField label={t("tasks.zone")}>
      <Combobox
        items={zones}
        value={value}
        onValueChange={(zone: string | null) => (zone ? onChange(zone) : undefined)}
      >
        <ComboboxInput size="sm" translate="no" />
        <ComboboxContent>
          <ComboboxEmpty>{t("tasks.noZone")}</ComboboxEmpty>
          <ComboboxList>
            {(zone: string) => (
              <ComboboxItem key={zone} value={zone}>
                <span translate="no">{zone}</span>
              </ComboboxItem>
            )}
          </ComboboxList>
        </ComboboxContent>
      </Combobox>
    </FormField>
  )
}
