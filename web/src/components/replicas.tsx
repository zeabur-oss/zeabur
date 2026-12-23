import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import FileTextIcon from "~icons/ph/file-text"

import { useLogsReadable } from "@/api/logs-access"
import { Explain, FoldedRows, Section } from "@/components/section"
import { plainReason, StatusDot, useStatusFacts } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { podLogsLink, podObjectLink } from "@/lib/place"
import {
  healthRank,
  podFacts,
  replicaCounts,
  shortPodName,
  type Pod,
  type Service,
} from "@/model/service"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"

const SHOWN = 5

/** A service's replicas, the ones in trouble first. */
export function Replicas({
  project,
  service,
  action,
  children,
}: {
  project: string
  service: Service
  action?: ReactNode
  /** Under the rows, such as what Zeabur cannot tell about them. */
  children?: ReactNode
}) {
  const t = useT()
  const { ready, desired } = replicaCounts(service)
  const pods = service.pods.toSorted((a, b) => healthRank[a.health] - healthRank[b.health])
  return (
    <Section
      id="replicas"
      title={<Explain means={t("explain.replicas")}>{t("pod.pods")}</Explain>}
      count={t("attention.ready", ready, desired)}
      action={action}
    >
      {pods.length === 0 ? (
        <p className="px-5 py-3.5 type-body text-secondary">{t("pod.none")}</p>
      ) : (
        <FoldedRows items={pods} limit={SHOWN} keyOf={(pod) => pod.name}>
          {(pod) => <ReplicaRow project={project} service={service} pod={pod} />}
        </FoldedRows>
      )}
      {children}
    </Section>
  )
}

function ReplicaRow({ project, service, pod }: { project: string; service: Service; pod: Pod }) {
  const t = useT()
  const { locale } = useI18n()
  const logs = useLogsReadable(project)
  const facts = useStatusFacts()(undefined, pod.restarts > 0 ? podFacts(pod) : undefined)
  const word = plainReason(t, pod.cause) ?? t(pod.ready ? "pod.ready" : "pod.notReady")
  const button = buttonVariants({ variant: "ghost", size: "xs" })
  return (
    <div className="flex min-h-14 min-w-0 items-center gap-3 px-5 py-2.5">
      <StatusDot health={pod.health} />
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="truncate font-mono text-sm font-medium" translate="no" title={pod.name}>
          {shortPodName(service, pod)}
        </span>
        <span className="flex flex-wrap gap-x-3 type-meta text-secondary">
          <span className={pod.health === "ok" ? "sr-only" : "text-main"}>{word}</span>
          {pod.node ? <span translate="no">{pod.node}</span> : null}
          {pod.createdAt ? (
            <span>{t("overview.started", formatAgo(pod.createdAt, locale))}</span>
          ) : null}
          {facts ? <span>{facts}</span> : null}
        </span>
      </div>
      <span className="flex shrink-0 items-center">
        {logs ? (
          <Link
            {...podLogsLink(project, service, pod.name)}
            className={button}
            aria-label={t("pod.logsOf", pod.name)}
          >
            <FileTextIcon aria-hidden="true" />
            {t("tab.logs")}
          </Link>
        ) : null}
        <Link
          {...podObjectLink(project, pod.name)}
          className={button}
          aria-label={t("yaml.label", pod.name)}
        >
          {t("pod.yaml")}
        </Link>
      </span>
    </div>
  )
}
