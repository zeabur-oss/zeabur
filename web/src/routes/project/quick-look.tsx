import { Section } from "@zeabur-oss/design-system/components/section"
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useEffect } from "react"
import ArrowLeftIcon from "~icons/ph/arrow-left"
import ArrowRightIcon from "~icons/ph/arrow-right"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import GlobeIcon from "~icons/ph/globe"
import XIcon from "~icons/ph/x"

import { isUnread } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { eventsAboutQuery } from "@/api/queries"
import { EventList } from "@/components/events"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { ServiceIcon } from "@/components/service-icon"
import { ServiceStatus, StatusDot } from "@/components/status"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import type { usePresence } from "@zeabur-oss/design-system/components/presence"
import { useT } from "@/i18n"
import { podLogsLink, podObjectLink, serviceLink } from "@/lib/place"
import { neighboursOf, otherEnd, type Edge } from "@/model/connections"
import { edgeText } from "@/model/evidence"
import {
  serviceTitle,
  eventObjects,
  podHealth,
  podReason,
  statusOf,
  type Service,
} from "@/model/service"

export function QuickLook({
  presence,
  project,
  service,
  services,
  edges,
  onClose,
  onSelect,
}: {
  presence: ReturnType<typeof usePresence>["props"]
  project: string
  service: Service
  services: Service[]
  edges: Edge[]
  onClose: () => void
  onSelect: (id: string) => void
}) {
  const t = useT()
  const logs = useLogsReadable(project)
  const { upstream, downstream } = neighboursOf(edges, service)
  const events = useQuery(eventsAboutQuery(project, eventObjects(service)))

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !document.querySelector("[role=dialog]")) onClose()
    }
    window.addEventListener("keydown", onKey)
    return () => window.removeEventListener("keydown", onKey)
  }, [onClose])

  // It slides in from beyond the edge; Safari would scroll the map to bring it into view.
  useEffect(() => presence.ref.current?.focus({ preventScroll: true }), [presence.ref])

  const row = (edge: Edge, direction: "in" | "out") => {
    const { id: otherId, service: other } = otherEnd(edge, direction, services)
    const DirectionIcon = direction === "out" ? ArrowRightIcon : ArrowLeftIcon
    return (
      <li key={edge.id} className="flex items-center gap-2 py-1.5 text-sm">
        <DirectionIcon className="size-3.5 shrink-0 text-secondary" aria-hidden="true" />
        {other ? (
          <Button
            variant="ghost"
            type="button"
            onClick={() => onSelect(otherId)}
            className="min-w-0 shrink"
            translate="no"
          >
            <StatusDot health={statusOf(other).health} />
            <span className="truncate">{serviceTitle(other)}</span>
          </Button>
        ) : (
          <span className="flex min-w-0 items-center gap-1.5 font-mono text-xs" translate="no">
            <GlobeIcon className="size-3.5 shrink-0 text-secondary" aria-hidden="true" />
            <span className="truncate">{otherId.replace(/^domain:/, "")}</span>
          </span>
        )}
        <span className="min-w-0 flex-1 truncate text-xs text-secondary" title={edgeText(edge, t)}>
          {edgeText(edge, t)}
        </span>
        {edge.inferred ? (
          <span className="shrink-0 type-meta text-secondary">{t("edge.inferred")}</span>
        ) : null}
      </li>
    )
  }

  return (
    <aside
      {...presence}
      tabIndex={-1}
      aria-label={t("quickLook.label", serviceTitle(service))}
      className="sheet-motion-end absolute inset-y-0 right-0 z-30 flex w-full flex-col overflow-y-auto border-l bg-background shadow-2xl outline-none sm:w-100"
    >
      <header className="flex flex-col gap-3 border-b p-4">
        <div className="flex items-start gap-3">
          <ServiceIcon service={service} size="lg" />
          <div className="flex min-w-0 flex-1 flex-col gap-1">
            <h2 className="truncate text-lg font-semibold" translate="no">
              {serviceTitle(service)}
            </h2>
            <span className="flex flex-wrap items-center gap-2">
              <ServiceStatus status={statusOf(service)} counts swap />
            </span>
          </div>
          <Button variant="ghost" icon onClick={onClose} aria-label={t("common.close")}>
            <XIcon aria-hidden="true" />
          </Button>
        </div>
        <Link {...serviceLink(project, service)} className={buttonVariants()}>
          <ArrowSquareOutIcon aria-hidden="true" data-icon="inline-start" />
          {t("quickLook.open")}
        </Link>
      </header>

      <Section level={3} id="ql-pods" title={t("pod.pods")} className="m-4">
        {service.pods.length === 0 ? (
          <p className="text-sm text-secondary">{t("pod.none")}</p>
        ) : (
          <ul className="flex flex-col">
            {service.pods.slice(0, 6).map((pod) => (
              <li key={pod.name} className="flex items-center gap-2 py-1 text-xs">
                <StatusDot health={podHealth(pod)} />
                <span className="min-w-0 truncate font-mono" translate="no">
                  {pod.name}
                </span>
                {!pod.ready ? (
                  <span className="shrink-0 text-fail">{podReason(pod) ?? t("pod.notReady")}</span>
                ) : null}
                <span className="ml-auto shrink-0 text-secondary tabular-nums">
                  ↻ {pod.restarts}
                </span>
                {logs ? (
                  <Link
                    {...podLogsLink(project, service, pod.name)}
                    className={buttonVariants({ variant: "ghost" })}
                  >
                    {t("tab.logs")}
                  </Link>
                ) : null}
                <Link
                  {...podObjectLink(project, pod.name)}
                  className={buttonVariants({ variant: "ghost", className: "-me-3" })}
                >
                  {t("pod.yaml")}
                </Link>
              </li>
            ))}
          </ul>
        )}
      </Section>

      <Section level={3} id="ql-up" title={t("quickLook.upstream")} className="m-4">
        {upstream.length === 0 ? (
          <p className="text-sm text-secondary">{t("quickLook.noUpstream")}</p>
        ) : (
          <ul className="flex flex-col">{upstream.map((e) => row(e, "in"))}</ul>
        )}
      </Section>
      <Section level={3} id="ql-down" title={t("quickLook.downstream")} className="m-4">
        {downstream.length === 0 ? (
          <p className="text-sm text-secondary">{t("quickLook.noDownstream")}</p>
        ) : (
          <ul className="flex flex-col">{downstream.map((e) => row(e, "out"))}</ul>
        )}
      </Section>

      <Section level={3} id="ql-events" title={t("project.events")} className="m-4">
        {events.isPending ? (
          <LoadingRows label={t("common.loading")} rows={2} />
        ) : isUnread(events) ? (
          <Problem error={events.error} what={t("refused.see", t("project.events"))} />
        ) : (
          <EventList events={events.data} limit={4} compact plain />
        )}
      </Section>
    </aside>
  )
}

/** The service's own events, or why the project's could not be read. */
