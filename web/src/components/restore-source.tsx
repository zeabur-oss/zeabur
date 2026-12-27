import { Card } from "@zeabur-oss/design-system/components/card"
import { Fact, Facts } from "@zeabur-oss/design-system/components/facts"
import { useT } from "@/i18n"

interface RestoreSourceProps {
  place?: string
  /** The Secret with the keys. */
  secret?: string
  note: string
}

/** Where a restore reads the backup and with which keys. */
export function RestoreSource({ place, secret, note }: RestoreSourceProps) {
  const t = useT()
  return (
    <div className="flex flex-col gap-2">
      <Card>
        <Facts>
          {place ? (
            <Fact label={t("restore.place")}>
              <span className="type-mono wrap-anywhere" translate="no">
                {place}
              </span>
            </Fact>
          ) : null}
          {secret ? (
            <Fact label={t("restore.keys")}>
              <span className="wrap-anywhere" translate="no">
                Secret <span className="type-mono">{secret}</span>
              </span>
            </Fact>
          ) : null}
        </Facts>
      </Card>
      <p className="type-meta text-secondary">{note}</p>
    </div>
  )
}
