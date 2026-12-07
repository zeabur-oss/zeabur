import type { Schemas } from "@/api/client"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { objectKey } from "@/lib/objects"
import type { Health } from "@/model/service"

const health: Record<Schemas.ReadinessStatus, Health> = {
  current: "ok",
  inProgress: "progress",
  failed: "fail",
}

type Kind = Pick<Schemas.ObjectKind, "group" | "version" | "resource" | "kind">

/**
 * The objects that belong to no service, database or volume, one table per kind with the columns
 * `kubectl get` prints, as the server read them.
 */
export function OtherResources({
  placement,
  kinds,
  onOpen,
}: {
  placement: Schemas.PlacementDocument
  kinds: Kind[]
  onOpen: (key: string) => void
}) {
  const t = useT()
  if (placement.other.length === 0) return null
  const groups = new Map<string, Schemas.OtherResource[]>()
  for (const item of placement.other) {
    const key = `${item.apiVersion} ${item.object.kind}`
    groups.set(key, [...(groups.get(key) ?? []), item])
  }
  return (
    <section aria-labelledby="other-resources" className="flex flex-col gap-2">
      <div>
        <h2 id="other-resources" className="text-sm font-medium">
          {t("objects.other.title")}
        </h2>
        <p className="type-meta text-muted-foreground">{t("objects.other.description")}</p>
      </div>
      <div className="flex flex-col gap-3">
        {[...groups.values()].map((items) => (
          <KindTable
            key={`${items[0]!.apiVersion} ${items[0]!.object.kind}`}
            items={items}
            columns={
              placement.columns.find(
                (c) => c.apiVersion === items[0]!.apiVersion && c.kind === items[0]!.object.kind,
              )?.columns
            }
            kind={kinds.find(
              (k) => k.group === items[0]!.object.group && k.kind === items[0]!.object.kind,
            )}
            onOpen={onOpen}
          />
        ))}
      </div>
    </section>
  )
}

function KindTable({
  items,
  columns,
  kind,
  onOpen,
}: {
  items: Schemas.OtherResource[]
  columns?: Schemas.TableColumnDefinition[]
  kind?: Kind
  onOpen: (key: string) => void
}) {
  const t = useT()
  const first = items[0]!
  const plain = kindName(t, first.object.kind)
  const version = first.apiVersion.split("/").at(-1) ?? first.apiVersion
  const headings = columns?.map((c) => c.name) ?? ["Name"]
  return (
    <div className="overflow-x-auto rounded-xl border border-v2-border bg-card">
      <table className="w-full text-sm">
        <caption className="border-b bg-muted/30 px-4 py-2 text-left font-medium">
          <span translate={plain === first.object.kind ? "no" : undefined}>{plain}</span>
          {plain === first.object.kind ? null : (
            <span className="ml-2 type-meta text-muted-foreground" translate="no">
              {first.object.kind}
            </span>
          )}
        </caption>
        <thead>
          <tr className="border-b text-left type-meta text-muted-foreground">
            <th scope="col" className="w-6 py-1.5 pl-4">
              <span className="sr-only">{t("objects.other.state")}</span>
            </th>
            {headings.map((name, index) => (
              <th
                key={index}
                scope="col"
                className="px-3 py-1.5 font-normal whitespace-nowrap uppercase"
                translate="no"
              >
                {name}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {items.map((item) => {
            const cells = columns ? item.cells : [item.object.name]
            const open = kind
              ? () =>
                  onOpen(
                    objectKey({
                      group: kind.group,
                      version,
                      resource: kind.resource,
                      name: item.object.name,
                    }),
                  )
              : undefined
            return (
              <tr
                key={item.object.name}
                onClick={open}
                className={open ? "cursor-pointer border-b last:border-b-0 hover:bg-hover" : ""}
              >
                <td className="py-2 pl-4">
                  <StatusDot health={item.state ? health[item.state] : "idle"} />
                </td>
                {cells.map((cell, index) => (
                  <td
                    key={index}
                    className={
                      index === 0
                        ? "max-w-64 truncate px-3 py-2 font-mono text-xs"
                        : "px-3 py-2 whitespace-nowrap text-muted-foreground tabular-nums"
                    }
                    translate="no"
                  >
                    {index === 0 && open ? (
                      <button
                        type="button"
                        onClick={(event) => {
                          event.stopPropagation()
                          open()
                        }}
                        className="focus-inset text-left"
                      >
                        {cell}
                      </button>
                    ) : (
                      (cell ?? "—")
                    )}
                  </td>
                ))}
              </tr>
            )
          })}
        </tbody>
      </table>
    </div>
  )
}
