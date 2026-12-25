import { optionWords } from "@/components/disks/words"
import { useT } from "@/i18n"
import { placeKey, placeOptions } from "@/model/disk"
import { chosenClass, classNamed, type ProjectStorage } from "@/model/storage"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

/** Where a new disk keeps its files, in plain words; nothing to ask in a cluster with one place. */
export function PlaceField({
  storage,
  value,
  engine,
  onChange,
}: {
  storage: ProjectStorage | undefined
  /** The class to send; `undefined` for the default. */
  value: string | undefined
  /** A database engine that keeps its own copy in each of several replicas. */
  engine?: string
  onChange: (storageClass: string | undefined) => void
}) {
  const t = useT()
  const options = placeOptions(storage)
  if (options.length < 2) return null
  const chosen = classNamed(storage, value)
  return (
    <div className="flex flex-col gap-2">
      <span id="disk-place" className="type-body font-medium text-main">
        {t("disk.fact.place")}
      </span>
      <RadioGroup
        aria-labelledby="disk-place"
        value={chosen ? placeKey(chosen) : ""}
        onValueChange={(key) => {
          const option = options.find((o) => o.key === key)
          if (option) onChange(chosenClass(storage, option.storageClass.name))
        }}
      >
        {options.map((option) => (
          <RadioOption key={option.key} value={option.key} {...optionWords(t, option, engine)} />
        ))}
      </RadioGroup>
    </div>
  )
}
