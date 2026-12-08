import { useQuery } from "@tanstack/react-query"
import { Button } from "@zeabur-oss/design-system/components/button"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"

import { buildsQuery, namespaceQuery } from "@/api/queries"
import { GateNote, useGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { ProjectRestricted, useAbout } from "@/components/security-profile"
import { useT } from "@/i18n"
import { builtContainers } from "@/model/builds"
import { profileChanges, profiles, type Profile } from "@/model/pod-security"
import type { Service } from "@/model/service"

/** Strict or Compatible settings for an existing service, written by a plan. The plan's review
 * shows what Kubernetes warns about the result. */
export function SecuritySection({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const planner = usePlanner(project)
  const gate = useGate(project, "changeServices")
  const builds = useQuery(buildsQuery(project)).data?.builds
  const enforced = useQuery(namespaceQuery(project)).data?.podSecurity ?? undefined
  const built = builds !== undefined && builtContainers(service, builds).length > 0
  const managed = service.provenance.tool
  const workload = { kind: service.kind, name: service.name }
  return (
    <section aria-labelledby="security-title" className="flex flex-col gap-3">
      <SectionHeader
        id="security-title"
        title={t("part.security")}
        description={t("security.hint")}
      />
      {managed ? null : <GateNote gate={gate} />}
      <div className="flex flex-col divide-y divide-v2-border rounded-xl border border-v2-border bg-card">
        {profiles.map((profile) => (
          <ProfileRow
            key={profile}
            profile={profile}
            built={built}
            enforced={enforced}
            disabled={!!managed || !gate.open}
            onUse={() =>
              planner.plan({
                title: t("title.security", service.name),
                changes: profileChanges(workload, profile),
                service: workload,
              })
            }
          />
        ))}
      </div>
      {planner.dialog}
    </section>
  )
}

function ProfileRow({
  profile,
  built,
  enforced,
  disabled,
  onUse,
}: {
  profile: Profile
  built: boolean
  enforced: string | undefined
  disabled: boolean
  onUse: () => void
}) {
  const t = useT()
  const about = useAbout(profile, built)
  const name = t(`security.profile.${profile}`)
  return (
    <div className="flex flex-col gap-3 p-5 sm:flex-row sm:items-start sm:justify-between">
      <div className="flex min-w-0 flex-col gap-1">
        <p className="type-body font-medium">{name}</p>
        <p className="type-meta text-muted-foreground">{about}</p>
        <ProjectRestricted profile={profile} enforced={enforced} />
      </div>
      <Button type="button" variant="outline" size="sm" disabled={disabled} onClick={onUse}>
        {t("security.use", name)}
      </Button>
    </div>
  )
}
