// The title of the table of disks, with its search and which disks it shows.
import { useNavigate } from "@tanstack/react-router"

import { useT } from "@/i18n"
import { FilterBox } from "@/routes/project/filter-box"
import type { ClusterDisksSearch } from "@/routes/search"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"
import { Select } from "@zeabur-oss/design-system/components/select"
import { ToggleGroup, ToggleGroupItem } from "@zeabur-oss/design-system/components/toggle-group"

/** More servers than this are chosen from a list. */
const BUTTONS = 4

export function DiskFilters({
  servers,
  withoutPod,
  search,
}: {
  servers: string[]
  /** How many disks no Pod uses; absent when the Pods were not read. */
  withoutPod?: number
  search: ClusterDisksSearch
}) {
  const t = useT()
  const navigate = useNavigate({ from: "/cluster/disks" })
  const set = (next: ClusterDisksSearch) =>
    void navigate({ search: (s) => ({ ...s, ...next }), replace: true })
  const several = servers.length > 1 ? servers : []
  const few = several.length <= BUTTONS
  const value = search.withoutPod ? "withoutPod" : search.server ? `server:${search.server}` : "all"
  const show = (next: string | undefined) =>
    set({
      withoutPod: next === "withoutPod" ? "1" : undefined,
      server: next?.startsWith("server:") ? next.slice("server:".length) : undefined,
    })
  return (
    <SectionHeader
      id="disk-all"
      title={t("disk.cluster.all")}
      action={
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <FilterBox
            value={search.q ?? ""}
            onChange={(q) => set({ q: q || undefined })}
            label={t("disk.cluster.search")}
            slash
            className="w-40"
          />
          <div className="max-w-full overflow-x-auto">
            <ToggleGroup
              variant="segmented"
              aria-label={t("disk.cluster.filter")}
              value={[value]}
              onValueChange={([next]) => show(next)}
            >
              <ToggleGroupItem value="all">{t("common.all")}</ToggleGroupItem>
              {withoutPod === undefined ? null : (
                <ToggleGroupItem value="withoutPod">
                  {t("disk.cluster.withoutPod", withoutPod)}
                </ToggleGroupItem>
              )}
              {few
                ? several.map((server) => (
                    <ToggleGroupItem key={server} value={`server:${server}`} translate="no">
                      {server}
                    </ToggleGroupItem>
                  ))
                : null}
            </ToggleGroup>
          </div>
          {few ? null : (
            <Select
              value={search.server ?? ""}
              translate="no"
              aria-label={t("disk.cluster.server")}
              onValueChange={(server) => show(server ? `server:${server}` : undefined)}
              items={[
                { value: "", label: t("disk.cluster.server") },
                ...several.map((server) => ({ value: server, label: server })),
              ]}
            />
          )}
        </div>
      }
    />
  )
}
