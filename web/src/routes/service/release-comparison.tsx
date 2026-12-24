import { useState } from "react"

import type { Schemas } from "@/api/client"
import { YamlDiff } from "@/components/yaml"
import { useSentence, useT } from "@/i18n"
import { Button } from "@zeabur-oss/design-system/components/button"

type Release = Schemas.WorkloadRelease

/** The settings a release has differently from the running one, then the two templates as YAML. */
export function Comparison({ release, current }: { release: Release; current: Release }) {
  const t = useT()
  const write = useSentence()
  const [yaml, setYaml] = useState(false)
  const differences = release.differences ?? []
  return (
    <div className="mt-2 flex min-w-0 flex-col items-start gap-2">
      {differences.length > 0 ? (
        <table className="w-full table-fixed text-left type-meta">
          <thead className="text-secondary">
            <tr className="border-b border-v2-border">
              {(["deployments.setting", "deployments.this", "deployments.running"] as const).map(
                (key) => (
                  <th key={key} scope="col" className="py-2 pr-4 font-medium last:pr-0">
                    {t(key)}
                  </th>
                ),
              )}
            </tr>
          </thead>
          <tbody className="divide-y divide-v2-border">
            {differences.map((d) => (
              <tr key={write(d.setting)} className="align-top">
                <th scope="row" className="py-2 pr-4 font-normal break-words text-main">
                  {write(d.setting)}
                </th>
                {d.this == null && d.current == null ? (
                  <td colSpan={2} className="py-2 text-tertiary">
                    {t("deployments.inYaml")}
                  </td>
                ) : (
                  <>
                    <Value>{d.this}</Value>
                    <Value>{d.current}</Value>
                  </>
                )}
              </tr>
            ))}
          </tbody>
        </table>
      ) : (
        <p className="type-body text-secondary">{t("deployments.same")}</p>
      )}
      {release.templateYaml === current.templateYaml ? null : (
        <Button variant="ghost" size="xs" aria-expanded={yaml} onClick={() => setYaml(!yaml)}>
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
    <td className="py-2 pr-4 break-words last:pr-0">
      {children == null ? (
        <span className="text-tertiary">{t("deployments.notSet")}</span>
      ) : (
        <span className="font-mono text-main" translate="no">
          {children || '""'}
        </span>
      )}
    </td>
  )
}
