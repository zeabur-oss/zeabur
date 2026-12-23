// Cluster → Settings: what a person sets up once, one page each, with the list of them at the left.
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"

import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import { ClusterFrame } from "@/routes/cluster/frame"
import { useMayChangeSettings } from "@/routes/cluster/may-change"

const pages = [
  { id: "general", to: "/cluster/settings", label: "cluster.general" },
  { id: "domains", to: "/cluster/domains", label: "cluster.domains" },
  { id: "notifications", to: "/cluster/notifications", label: "notify.title" },
  { id: "github", to: "/cluster/github-app", label: "cluster.github" },
] as const

type SettingsPage = (typeof pages)[number]["id"]

export function SettingsFrame({ page, children }: { page: SettingsPage; children: ReactNode }) {
  const t = useT()
  const general = useMayChangeSettings()
  return (
    <ClusterFrame tab="settings">
      <div className="@container">
        <div className="grid gap-x-10 gap-y-6 @3xl:grid-cols-side-nav">
          <nav aria-label={t("cluster.settings")}>
            <ul className="flex flex-wrap gap-1 @3xl:flex-col">
              {pages
                .filter(({ id }) => id !== "general" || general || page === "general")
                .map(({ id, to, label }) => (
                  <li key={id}>
                    <Link
                      to={to}
                      aria-current={id === page ? "page" : undefined}
                      className={cn(
                        "flex h-8 items-center rounded-lg px-3 focus-inset type-body",
                        id === page
                          ? "bg-v2-surface-hover font-medium text-main"
                          : "text-secondary hover:text-main",
                      )}
                    >
                      {t(label)}
                    </Link>
                  </li>
                ))}
            </ul>
          </nav>
          <div className="flex min-w-0 flex-col gap-8">{children}</div>
        </div>
      </div>
    </ClusterFrame>
  )
}
