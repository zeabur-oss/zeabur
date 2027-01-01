import { queryOptions } from "@tanstack/react-query"

import * as zeabur from "@/api/zeabur"

export const whoamiQuery = queryOptions({
  queryKey: ["whoami"],
  queryFn: async ({ signal }) => await zeabur.getWhoAmI({ signal }),
  staleTime: Infinity,
})

export const sessionQuery = queryOptions({
  queryKey: ["session"],
  queryFn: async ({ signal }) => await zeabur.getSession({ signal }),
  staleTime: 30_000,
})
