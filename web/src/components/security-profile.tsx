import { useQuery } from "@tanstack/react-query"
import { Select } from "@zeabur-oss/design-system/components/select"

import { namespaceQuery } from "@/api/queries/projects"
import { FormField } from "@/components/form-field"
import { useT } from "@/i18n"
import { profiles, type Profile } from "@/model/pod-security"

/** Strict or Compatible for a new service, with what each means and, in a project that still
 * enforces restricted, that Compatible will not start there. */
export function SecurityProfileField({
  project,
  value,
  built,
  picked,
  onChange,
}: {
  project: string
  value: Profile
  /** Built from Git, where the build, not an image's name, decides the user. */
  built?: boolean
  /** Why Zeabur chose `value`, until the person chooses. */
  picked?: string
  onChange: (profile: Profile) => void
}) {
  const t = useT()
  const enforced = useQuery(namespaceQuery(project)).data?.podSecurity ?? undefined
  const about = useAbout(value, built)
  return (
    <div className="flex flex-col gap-2">
      <FormField label={t("part.security")} hint={picked ? `${picked} ${about}` : about}>
        <Select
          size="sm"
          value={value}
          onValueChange={(profile) => onChange(profile as Profile)}
          items={profiles.map((p) => ({ value: p, label: t(`security.profile.${p}`) }))}
        />
      </FormField>
      <ProjectRestricted profile={value} enforced={enforced} />
    </div>
  )
}

/** That a Compatible service will not start in a project that enforces restricted. */
export function ProjectRestricted({
  profile,
  enforced,
}: {
  profile: Profile
  enforced: string | undefined
}) {
  const t = useT()
  return profile === "baseline" && enforced === "restricted" ? (
    <p className="type-meta text-muted-foreground">{t("security.projectRestricted")}</p>
  ) : null
}

export function useAbout(profile: Profile, built: boolean | undefined): string {
  const t = useT()
  return built && profile === "restricted"
    ? t("security.aboutBuilt")
    : t(`security.about.${profile}`)
}
