import { InstallAlert } from "@/components/install-alert"
import { useT } from "@/i18n"
import { missing, type AppTemplate } from "@/model/app-templates"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"

/** What the cluster lacks for the template, and what Zeabur cannot tell. */
export function Requirements({
  template,
  issuer,
}: {
  template: AppTemplate
  issuer?: string | null
}) {
  const t = useT()
  const unknown = template.requires.filter((r) => r.state === "unknown")
  return (
    <>
      {missing(template).length > 0 ? <Missing template={template} /> : null}
      {template.needsClusterIssuer && !issuer ? (
        <Alert variant="warn">
          <AlertDescription>{t("add.templateNoIssuer")}</AlertDescription>
        </Alert>
      ) : null}
      {unknown.length > 0 ? (
        <p className="type-body text-secondary">
          {t(
            "add.templateUnknown",
            t(
              "common.list",
              unknown.map((r) => r.name),
            ),
          )}
        </p>
      ) : null}
    </>
  )
}

function Missing({ template }: { template: AppTemplate }) {
  const t = useT()
  const absent = missing(template)
  const components = absent.flatMap((r) => (r.component ? [{ id: r.component, name: r.name }] : []))
  return (
    <InstallAlert
      variant="warn"
      title={t(
        "add.installFirst",
        t(
          "common.list",
          absent.map((r) => r.name),
        ),
      )}
      text={t("add.templateMissingBody", absent.length > 1)}
      components={components}
    />
  )
}
