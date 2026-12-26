// What a person sets on a server: which services can use it, and its labels.
import { Section } from "@zeabur-oss/design-system/components/section"
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { reservationQuery } from "@/api/reservation"
import { useClusterGate } from "@/components/gate"
import { SettingButton, SettingRow } from "@/components/setting-rows"
import { useT } from "@/i18n"
import { labelText } from "@/model/reservation"
import { LabelsDrawer } from "@/routes/cluster/server-labels"
import { ReserveDrawer } from "@/routes/cluster/server-reserve"
import { Card } from "@zeabur-oss/design-system/components/card"

type NodeView = Schemas.NodeView

export function ServerSettings({ node, servers }: { node: NodeView; servers: NodeView[] }) {
  const t = useT()
  const change = useClusterGate("changeNodes").open
  const [open, setOpen] = useState<"who" | "labels">()
  const close = () => setOpen(undefined)
  const labels = Object.entries(node.labels).map(([key, value]) => labelText(key, value))
  return (
    <div id="server-settings" className="scroll-mt-6">
      <Section id="server-settings-title" title={t("server.settings")}>
        <Card>
          <SettingRow label={t("reserve.who")} hint={<Who node={node} />}>
            {change ? (
              <SettingButton
                label={t("server.settings.edit", t("reserve.who"))}
                onClick={() => setOpen("who")}
              >
                {t("common.edit")}
              </SettingButton>
            ) : null}
          </SettingRow>
          <SettingRow
            label={t("labels.title")}
            hint={
              labels.length > 0 ? (
                <span className="type-mono wrap-anywhere" translate="no">
                  {labels.join(t("common.sep"))}
                </span>
              ) : (
                t("labels.none")
              )
            }
          >
            {change ? (
              <SettingButton
                label={t("server.settings.edit", t("labels.title"))}
                onClick={() => setOpen("labels")}
              >
                {t("common.edit")}
              </SettingButton>
            ) : null}
          </SettingRow>
        </Card>
        {open === "who" ? <ReserveDrawer node={node} onClose={close} /> : null}
        {open === "labels" ? <LabelsDrawer node={node} servers={servers} onClose={close} /> : null}
      </Section>
    </div>
  )
}

const NAMES_SHOWN = 4

/** Who can use the server. The names are read only for a reserved server. */
function Who({ node }: { node: NodeView }) {
  const t = useT()
  const { data } = useQuery({ ...reservationQuery(node.name), enabled: node.reserved })
  if (!node.reserved) return t(node.restricted ? "reserve.limited" : "reserve.all")
  if (!data) return t("node.restricted")
  const names = data.services.filter((s) => s.allowed).map((s) => s.workload.name)
  if (names.length === 0) return t("reserve.nobody")
  const more = names.length - NAMES_SHOWN
  return t("reserve.for", [
    ...names.slice(0, NAMES_SHOWN),
    ...(more > 0 ? [t("common.more", more)] : []),
  ])
}
