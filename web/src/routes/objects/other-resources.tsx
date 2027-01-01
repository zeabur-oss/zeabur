import { useQuery } from "@tanstack/react-query"

import { isUnread, type Schemas } from "@/api/client"
import { placementQuery } from "@/api/queries/objects"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Problem } from "@/components/problem"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { objectKey } from "@/lib/objects"

type Kind = Pick<Schemas.ObjectKind, "group" | "version" | "resource" | "kind">

/**
 * The objects that belong to no service, database or disk, one table per kind with the columns
 * `kubectl get` prints, as the server read them.
 */
export function OtherResources({
  project,
  kinds,
  onOpen,
}: {
  project: string
  kinds: Kind[]
  onOpen: (key: string) => void
}) {
  const t = useT()
  const query = useQuery(placementQuery(project))
  const placement = query.data
  const retry = (
    <Button
      size="sm"
      variant="outline"
      disabled={query.isFetching}
      onClick={() => void query.refetch()}
    >
      {t("common.retry")}
    </Button>
  )
  const warning = isUnread(query) ? (
    <Problem error={query.error} action={retry} />
  ) : placement?.errors.length ? (
    <div role="alert" className="flex flex-col items-start gap-2 text-sm">
      {placement.errors.map((error, index) => (
        <p key={index}>
          {error.code} {error.reason} {error.message}
        </p>
      ))}
      {retry}
    </div>
  ) : null
  if (!placement || placement.other.length === 0) return warning
  const groups = new Map<string, Group>()
  for (const item of placement.other) {
    const key = `${item.apiVersion} ${item.object.kind}`
    const group = groups.get(key)
    if (group) group.items.push(item)
    else
      groups.set(key, {
        key,
        apiVersion: item.apiVersion,
        group: item.object.group,
        kind: item.object.kind,
        items: [item],
      })
  }
  return (
    <section aria-labelledby="other-resources" className="flex flex-col gap-2">
      <div>
        <h2 id="other-resources" className="text-sm font-medium">
          {t("objects.other.title")}
        </h2>
        <p className="type-meta text-muted-foreground">{t("objects.other.description")}</p>
      </div>
      {warning}
      <div className="flex flex-col gap-3">
        {[...groups.values()].map((g) => (
          <KindTable
            key={g.key}
            group={g}
            columns={
              placement.columns.find((c) => c.apiVersion === g.apiVersion && c.kind === g.kind)
                ?.columns
            }
            kind={kinds.find((k) => k.group === g.group && k.kind === g.kind)}
            onOpen={onOpen}
          />
        ))}
      </div>
    </section>
  )
}

/**
 * The cells of one row. An object with no Table row, as when it was deleted between the two
 * reads, shows its name and blank columns.
 */
export function rowCells(
  item: Pick<Schemas.OtherResource, "object" | "cells">,
  columns?: Schemas.TableColumnDefinition[],
): (string | null)[] {
  if (columns && item.cells.length > 0) return item.cells
  return [item.object.name, ...Array<null>(Math.max((columns?.length ?? 1) - 1, 0)).fill(null)]
}

interface Group {
  key: string
  apiVersion: string
  group: string
  kind: string
  items: Schemas.OtherResource[]
}

function KindTable({
  group,
  columns,
  kind,
  onOpen,
}: {
  group: Group
  columns?: Schemas.TableColumnDefinition[]
  kind?: Kind
  onOpen: (key: string) => void
}) {
  const t = useT()
  const plain = kindName(t, group.kind)
  const version = group.apiVersion.split("/").at(-1) ?? group.apiVersion
  const headings = columns?.map((c) => c.name) ?? ["Name"]
  return (
    <div className="overflow-x-auto rounded-xl border border-v2-border bg-card">
      <table className="w-full text-sm">
        <caption className="border-b bg-muted/30 px-4 py-2 text-left font-medium">
          <span translate={plain === group.kind ? "no" : undefined}>{plain}</span>
          {plain === group.kind ? null : (
            <span className="ml-2 type-meta text-muted-foreground" translate="no">
              {group.kind}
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
                className="px-3 py-1.5 font-normal whitespace-nowrap"
                translate="no"
              >
                {name}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {group.items.map((item) => {
            const cells = rowCells(item, columns)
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
                  <StatusDot health={item.health} />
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
