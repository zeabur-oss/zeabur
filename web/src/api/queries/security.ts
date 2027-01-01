import { queryOptions } from "@tanstack/react-query"

import * as zeabur from "@/api/zeabur"

/** Whom CrowdSec blocks and whether it works. Each read runs commands in its Pods, so it is read
 * once per visit and not again on its own. */
export const crowdSecQuery = queryOptions({
  queryKey: ["cluster", "crowdsec"],
  queryFn: ({ signal }) => zeabur.getCrowdSec({ signal }),
  retryOnMount: false,
})

const SCAN_POLL_MS = 120_000

/** A scan runs when an image changes, and about once a day after that. It takes minutes. */
export const serviceVulnerabilitiesQuery = (project: string, kind: string, name: string) =>
  queryOptions({
    queryKey: ["project", project, "vulnerabilities", kind, name],
    queryFn: async ({ signal }) =>
      await zeabur.getServiceVulnerabilities(project, kind, name, { signal }),
    staleTime: 60_000,
    refetchInterval: SCAN_POLL_MS,
  })

/** The scans and the alerts of every service. The page of one service polls its alerts sooner. */
export const clusterSecurityQuery = queryOptions({
  queryKey: ["cluster", "security"],
  queryFn: async ({ signal }) => await zeabur.getClusterSecurity({ signal }),
  staleTime: 60_000,
})

/** The attacks on the project's hosts. The read runs a command in a Pod and can take seconds. */
export const projectAttacksQuery = (project: string) =>
  queryOptions({
    queryKey: ["project", project, "attacks"],
    queryFn: async ({ signal }) => await zeabur.getProjectAttacks(project, { signal }),
    staleTime: 5 * 60_000,
    retry: false,
  })
