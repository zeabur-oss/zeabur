// The project page's menu: restart all services, and the lists the page does not show.
import { useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"
import DotsThreeIcon from "~icons/ph/dots-three"

import type { Schemas } from "@/api/client"
import { projectQuery } from "@/api/queries"
import { GatedMenuItem, useGates } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { refusedAmong } from "@/components/refused"
import { useT } from "@/i18n"
import { restartAll, restartable } from "@/routes/project/restart"
import type { Project } from "@/model/service"
import { folded } from "@/model/alerts"
import { refusedPlaces, useProjectEvents } from "@/routes/project/data"
import { Activity, Alerts, Domains, hasDomains, useProjectAlerts } from "@/routes/project/side"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"

type Part = "activity" | "alerts" | "domains"

export function ProjectMenu({
  project,
  data,
  unreadable,
}: {
  project: string
  data: Project
  unreadable: Schemas.Status[]
}) {
  const t = useT()
  const [open, setOpen] = useState<Part>()
  const alerts = useProjectAlerts(project)
  const events = useProjectEvents(project)
  const routes = refusedAmong(unreadable, refusedPlaces.routes)
  // With the workloads of databases, which restart too.
  const services = useQuery(projectQuery(project)).data?.services.filter(restartable) ?? []
  const planner = usePlanner(project)
  const gate = useGates(project)("changeServices")
  const parts: { part: Part; title: string; label?: string; body: () => ReactNode }[] = [
    ...(hasDomains(data, routes)
      ? [
          {
            part: "domains" as const,
            title: t("common.domains"),
            body: () => <Domains project={project} data={data} refused={routes} />,
          },
        ]
      : []),
    ...(alerts
      ? [
          {
            part: "alerts" as const,
            title: t("alerts.title"),
            label:
              alerts.items.length > 0
                ? [t("alerts.title"), folded(alerts.items).length].join(t("common.gap"))
                : undefined,
            body: () => <Alerts project={project} services={data.services} />,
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
        <MenuTrigger
          render={<Button variant="outline" size="icon-sm" aria-label={t("project.menu")} />}
        >
          <DotsThreeIcon aria-hidden="true" />
        </MenuTrigger>
        <MenuContent align="end">
          {services.length > 0 ? (
            <GatedMenuItem gate={gate} onClick={() => planner.plan(restartAll(t, services))}>
              {t("projectSettings.restartAll")}
            </GatedMenuItem>
          ) : null}
          {parts.map((p) => (
            <MenuItem key={p.part} onClick={() => setOpen(p.part)}>
              {p.label ?? p.title}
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
        size="xl"
      >
        {shown?.body()}
      </Drawer>
      {planner.dialog}
    </>
  )
}
