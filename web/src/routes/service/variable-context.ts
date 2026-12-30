import { createContext, useContext } from "react"

import type { Gate } from "@/components/gate"
import type { DatabaseSummary } from "@/model/databases"
import type { KeyRef } from "@/model/env-edit"
import type { Service } from "@/model/service"
import type { EnvEditor } from "@/routes/service/use-env-editor"
import type { SecretValues } from "@/routes/service/use-secret-values"

/** What each group and row of the Variables tab needs. */
export interface Variables {
  project: string
  service: Service
  /** Several containers, so the groups say whose a variable is. */
  multi: boolean
  editor: EnvEditor
  secrets: SecretValues
  configMaps: ReadonlyMap<string, Record<string, string>>
  databases: DatabaseSummary[]
  /** The databases could not be read, so whether one can be connected is not known. */
  databasesUnread: boolean
  /** The value of a key, when known: a Secret's once it is shown. */
  valueOf: (ref: KeyRef) => string | undefined
  /** The list may be edited: no other tool manages the service. */
  editable: boolean
  change: Gate
  readSecrets: Gate
  /** The services a variable's value points to. */
  targetsOf: (container: string, name: string) => { kind: string; name: string }[]
  /** Whether the search leaves a variable with these words in the list. */
  matches: (...words: (string | null | undefined)[]) => boolean
  /** What was searched for. */
  query: string
  clearQuery: () => void
  openObject: (object: { kind: KeyRef["kind"]; name: string; key?: string }) => void
  disconnect: (container: string, name: string) => void
  /** Asks for the key to move a row's value into. */
  askMove: (rowId: string) => void
}

export const VariablesContext = createContext<Variables | null>(null)

export function useVariables(): Variables {
  const variables = useContext(VariablesContext)
  if (!variables) throw new Error("outside the Variables tab")
  return variables
}
