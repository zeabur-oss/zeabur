// The project page's menu: restart all services, and the lists the page does not show.
import { RefreshItem } from "@/components/freshness"
import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"
import DotsThreeIcon from "~icons/ph/dots-three"

import { reading, type Schemas } from "@/api/client"
import { projectQuery } from "@/api/queries"
import { DisabledMenuItem, GatedMenuItem, useGates } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { refusedAmong, resourceName } from "@/components/refused"
import { useT } from "@/i18n"
import { PHONE, useMedia } from "@/lib/media"
import { restartAll, restartable } from "@/routes/project/restart"
import type { Project } from "@/model/service"
import { refusedPlaces, restartKinds, useProjectEvents } from "@/routes/project/data"
import { Activity, Domains, hasDomains } from "@/routes/project/side"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"

type Part = "activity" | "domains"

export function ProjectMenu({
  project,
  data,
  unreadable,
  updatedAt,
}: {
  project: string
  data: Project
  unreadable: Schemas.Status[]
  updatedAt: number
}) {
  const t = useT()
  const phone = useMedia(PHONE)
  const [open, setOpen] = useState<Part>()
  const events = useProjectEvents(project)
  const routes = refusedAmong(unreadable, refusedPlaces.routes)
  // With the workloads of databases, which restart too.
  const view = reading(useQuery(projectQuery(project)))
  const services = view.state === "known" ? view.data.services.filter(restartable) : []
  const missing = new Set(refusedAmong(unreadable, restartKinds).map((e) => resourceName(t, e)))
  if (view.state === "failed") missing.add(t("projectSettings.unreadServices"))
  const planner = usePlanner(project)
  const gate = useGates(project)("changeServices")
  const parts: { part: Part; title: string; body: () => ReactNode }[] = [
    ...(hasDomains(data, routes)
      ? [
          {
            part: "domains" as const,
            title: t("common.domains"),
            body: () => <Domains project={project} data={data} refused={routes} />,
          },
        ]
      : []),
    {
      part: "activity",
      title: t("project.activity"),
      body: () => (
        <Activity
          project={project}
          services={data.services}
          events={events}
          unreadable={unreadable}
        />
      ),
    },
  ]
  const shown = parts.find((p) => p.part === open)
  return (
    <>
      <Menu>
        <MenuTrigger render={<Button variant="secondary" icon aria-label={t("project.menu")} />}>
          <DotsThreeIcon aria-hidden="true" />
        </MenuTrigger>
        <MenuContent align="end">
          {phone ? <RefreshItem project={project} updatedAt={updatedAt} /> : null}
          {missing.size ? (
            <DisabledMenuItem
              reason={t("projectSettings.restartUnread", t("common.list", [...missing]))}
            >
              {t("projectSettings.restartAll")}
            </DisabledMenuItem>
          ) : services.length > 0 ? (
            <GatedMenuItem gate={gate} onClick={() => planner.plan(restartAll(t, services))}>
              {t("projectSettings.restartAll")}
            </GatedMenuItem>
          ) : null}
          {parts.map((p) => (
            <MenuItem key={p.part} onClick={() => setOpen(p.part)}>
              {p.title}
            </MenuItem>
          ))}
        </MenuContent>
      </Menu>
      <Drawer
        open={shown !== undefined}
        onOpenChange={(next) => {
          if (!next) setOpen(undefined)
        }}
        title={shown?.title}
        closeLabel={t("common.close")}
      >
        {shown?.body()}
      </Drawer>
      {planner.dialog}
    </>
  )
}
