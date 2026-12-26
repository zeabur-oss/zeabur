import { Hint } from "@/components/bits"
import { useT } from "@/i18n"
import type { Service } from "@/model/service"
import { hasUsage } from "@/model/usage"
import { ServiceUsage } from "@/routes/service/usage"

import { Card } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@zeabur-oss/design-system/components/table"

export function MetricsTab({ project, service }: { project: string; service: Service }) {
  return hasUsage(service) ? (
    <ServiceUsage project={project} service={service} />
  ) : (
    <ResourcesCard service={service} />
  )
}

function cell(value?: string | null) {
  return value ? (
    <span className="font-mono">{value}</span>
  ) : (
    <span className="text-secondary">—</span>
  )
}

function ResourcesCard({ service }: { service: Service }) {
  const t = useT()
  const containers = service.containers.filter((c) => !c.init)
  return (
    <Section
      title={t("resources.title")}
      action={<Hint label={t("resources.title")}>{t("resources.hint")}</Hint>}
    >
      <Card>
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>{containers.length > 1 ? t("resources.container") : ""}</TableHead>
              <TableHead>{t("resources.cpu")}</TableHead>
              <TableHead>{t("resources.memory")}</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {containers.flatMap((container) =>
              (["requests", "limits"] as const).map((which) => (
                <TableRow key={`${container.name}/${which}`}>
                  <TableCell>
                    {containers.length > 1 ? (
                      <span className="mr-1.5 font-mono text-main" translate="no">
                        {container.name}
                      </span>
                    ) : null}
                    {t(`resources.${which}`)}
                  </TableCell>
                  <TableCell>{cell(container.resources?.[which]?.cpu)}</TableCell>
                  <TableCell>{cell(container.resources?.[which]?.memory)}</TableCell>
                </TableRow>
              )),
            )}
          </TableBody>
        </Table>
      </Card>
    </Section>
  )
}
