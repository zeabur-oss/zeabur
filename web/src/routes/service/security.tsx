import { useQuery } from "@tanstack/react-query"

import { buildsQuery } from "@/api/queries/deployments"
import { namespaceQuery } from "@/api/queries/projects"
import { saidEdit, useHold } from "@/components/plan/draft"
import { bounded } from "@/components/plan/groups"
import { useEdit } from "@/components/plan/use-edit"
import { ProjectRestricted, useAbout } from "@/components/security-profile"
import { SettingRow, useReadOnly } from "@/components/setting-rows"
import { useT, type Translate } from "@/i18n"
import { builtContainers } from "@/model/builds"
import { profileChanges, profiles, type Profile } from "@/model/pod-security"
import type { Service } from "@/model/service"
import { Select } from "@zeabur-oss/design-system/components/select"

/** Strict or Compatible settings for an existing service. */
export function SecurityRow({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const readOnly = useReadOnly()
  const current = profiles.find((p) => p === service.podSecurity)
  const { before, value: profile, set, applied } = useEdit(current)
  const workload = { kind: service.kind, name: service.name }
  useHold(
    "security",
    !readOnly && profile && profile !== before
      ? {
          changes: profileChanges(workload, profile),
          said: [
            saidEdit(
              t("security.label"),
              t(`security.profile.${before ?? "mixed"}`),
              t(`security.profile.${profile}`),
            ),
          ],
          scope: { ops: ["securityProfile"], workload },
          applied,
        }
      : undefined,
  )
  const items = profiles.map((p) => ({ value: p, label: t(`security.profile.${p}`) }))
  const mixed = { value: "mixed" as const, label: t("security.profile.mixed") }
  return (
    <SettingRow
      label={t("security.label")}
      hint={
        profile ? (
          <About project={project} service={service} profile={profile} />
        ) : (
          mixedAbout(t, service)
        )
      }
      value={profile ? t(`security.profile.${profile}`) : mixed.label}
    >
      <Select<Profile | "mixed">
        size="sm"
        aria-label={t("security.label")}
        // A profile leaves these settings in the YAML, so the plan refuses one.
        disabled={service.reachesHost}
        value={profile ?? "mixed"}
        onValueChange={(next) => set(next === "mixed" ? undefined : next)}
        items={before ? items : [mixed, ...items]}
      />
    </SettingRow>
  )
}

/** Why the service has neither profile. */
function mixedAbout(t: Translate, service: Service): string {
  if (service.reachesHost) return t("security.about.reachesHost")
  const set = (service.breaksRestricted ?? []).flatMap((s) =>
    s.value === undefined || s.value === null ? [] : [`${s.field}: ${s.value}`],
  )
  if (set.length === 0) return t("security.about.mixed")
  return t("security.about.breaksStrict", bounded(t, [...new Set(set)]).text)
}

/** What the profile lets the containers do, and whether the project admits it. */
function About({
  project,
  service,
  profile,
}: {
  project: string
  service: Service
  profile: Profile
}) {
  const builds = useQuery(buildsQuery(project)).data?.builds ?? []
  const enforced = useQuery(namespaceQuery(project)).data?.podSecurity ?? undefined
  const about = useAbout(profile, builtContainers(service, builds).length > 0)
  return (
    <>
      {about}
      <ProjectRestricted profile={profile} enforced={enforced} />
    </>
  )
}
