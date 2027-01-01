// Your account (`/api/v1/account`) and the members of Zeabur Identity (`/api/v1/members`).
import { queryOptions, skipToken } from "@tanstack/react-query"

import { type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { queryClient, reviewOnce } from "@/api/query-client"

export const accountQuery = queryOptions({
  queryKey: ["account"],
  queryFn: async ({ signal }) => await zeabur.getAccount({ signal }),
})

export const clusterAdminQuery = queryOptions({
  queryKey: ["account", "cluster-admin"],
  queryFn: async ({ signal }) => await zeabur.getClusterAdmin({ signal }),
})

export const membersQuery = queryOptions({
  queryKey: ["members"],
  queryFn: async ({ signal }) => await zeabur.listMembers({ signal }),
})

/** What a token can do now, as the cluster answers it. Under `members`, so a change of one reads it
 * again. */
export const tokenRightsQuery = (name: string) =>
  queryOptions({
    queryKey: ["members", "token-rights", name],
    queryFn: async ({ signal }) => await zeabur.getTokenRights(name, { signal }),
  })

/** The apps members can sign in to, for cluster administrators. Under `members`, so a change of one
 * reads it again. */
export const connectedAppsQuery = queryOptions({
  queryKey: ["members", "apps"],
  queryFn: async ({ signal }) => await zeabur.listConnectedApps({ signal }),
})

export function refreshMembers() {
  void queryClient.invalidateQueries({ queryKey: ["members"] })
}

export type SetupLink = Schemas.SetupLinkView

export type MemberChange = Schemas.MemberChange
type MemberPlan = Schemas.MemberPlan

/** The objects a change to the members writes; writes nothing. Without a change nothing is read. */
export const memberPlanQuery = (change: MemberChange | undefined) =>
  queryOptions({
    queryKey: ["member-plan", change],
    queryFn: change
      ? async ({ signal }): Promise<MemberPlan> => await zeabur.planMemberChange(change, { signal })
      : skipToken,
    ...reviewOnce,
  })

/** Applies the writes a plan of `change` returned. */
export async function applyMemberChange(
  change: MemberChange,
  writes: Schemas.ClusterWrite[],
): Promise<Schemas.MemberApplied> {
  return await zeabur.applyMemberChange({ change, writes })
}

export async function revokeInvitation(name: string): Promise<void> {
  await zeabur.revokeInvitation(name)
}

export async function createSetupLink(username: string, reset: boolean): Promise<SetupLink> {
  return await zeabur.createSetupLink(username, { reset })
}

export async function removeCredential(username: string, id: string): Promise<void> {
  await zeabur.removeMemberCredential(username, id)
}
