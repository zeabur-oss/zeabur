import { useState } from "react"

import type { Schemas } from "@/api/client"
import { YamlDiff } from "@/components/yaml"
import { useSentence, useT } from "@/i18n"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@zeabur-oss/design-system/components/table"

type Release = Schemas.WorkloadRelease

/** The settings a release has differently from the running one, then the two templates as YAML. */
export function Comparison({ release, current }: { release: Release; current: Release }) {
  const t = useT()
  const write = useSentence()
  const [yaml, setYaml] = useState(false)
  const differences = release.differences ?? []
  return (
    <div className="flex min-w-0 flex-col items-start gap-1">
      {differences.length > 0 ? (
        <Table className="table-fixed">
          <TableHeader>
            <TableRow>
              {(["deployments.setting", "deployments.this", "deployments.running"] as const).map(
                (key) => (
                  <TableHead key={key}>{t(key)}</TableHead>
                ),
              )}
            </TableRow>
          </TableHeader>
          <TableBody>
            {differences.map((d) => (
              <TableRow key={write(d.setting)}>
                <TableCell className="wrap-anywhere whitespace-normal">
                  {write(d.setting)}
                </TableCell>
                {d.this == null && d.current == null ? (
                  <TableCell colSpan={2}>
                    <span className="text-tertiary">{t("deployments.inYaml")}</span>
                  </TableCell>
                ) : (
                  <>
                    <Value>{d.this}</Value>
                    <Value>{d.current}</Value>
                  </>
                )}
              </TableRow>
            ))}
          </TableBody>
        </Table>
      ) : (
        <p className="text-sm text-secondary">{t("deployments.same")}</p>
      )}
      <p className="text-xs text-tertiary">
        {t("changes.release", release.revision)}
        {release.images.map((image) => (
          <span key={image} className="ml-3 type-mono wrap-anywhere" translate="no">
            {image}
          </span>
        ))}
      </p>
      {release.templateYaml === current.templateYaml ? null : (
        <Button
          variant="ghost"
          size="sm"
          className="-ml-2"
          aria-expanded={yaml}
          onClick={() => setYaml(!yaml)}
        >
          {t("deployments.yaml")}
        </Button>
      )}
      {yaml ? (
        <div className="w-full min-w-0">
          <YamlDiff before={release.templateYaml} after={current.templateYaml} />
        </div>
      ) : null}
    </div>
  )
}

function Value({ children }: { children?: string | null }) {
  const t = useT()
  return (
    <TableCell className="wrap-anywhere whitespace-normal">
      {children == null ? (
        <span className="text-tertiary">{t("deployments.notSet")}</span>
      ) : (
        <span className="type-mono" translate="no">
          {children || '""'}
        </span>
      )}
    </TableCell>
  )
}
