// What uses an installed component: the services, databases, disks and object stores.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import { isStatus, isUnread, type Schemas } from "@/api/client"
import { componentUsersQuery } from "@/api/queries/components"
import { Entry, FoldedRows, Sheet } from "@/components/section"
import { useT, type Translate } from "@/i18n"
import { claimObjectLink, databaseLink, objectStorageLink, serviceLink } from "@/lib/place"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"

type User = Schemas.ComponentUser

const keyOf = ({ namespace, kind, name }: User) => `${namespace}/${kind}/${name}`

const linkClass = buttonVariants({ variant: "ghost", size: "sm" })

/** Where the person sees it; none for an object that has no page of its own. */
function UserLink({ user: { namespace, kind, name, database } }: { user: User }) {
  const t = useT()
  const text = t("components.view")
  if (database)
    return (
      <Link {...databaseLink(namespace, { name, ...database })} className={linkClass}>
        {text}
      </Link>
    )
  switch (kind) {
    case "Deployment":
    case "StatefulSet":
    case "DaemonSet":
    case "CronJob":
      return (
        <Link {...serviceLink(namespace, { kind, name })} className={linkClass}>
          {text}
        </Link>
      )
    case "Seaweed":
      return (
        <Link {...objectStorageLink(namespace, { name })} className={linkClass}>
          {text}
        </Link>
      )
    case "PersistentVolumeClaim":
      return (
        <Link {...claimObjectLink(namespace, name)} className={linkClass}>
          {text}
        </Link>
      )
    default:
      return null
  }
}

function Unread({ error }: { error: Error }) {
  const t = useT()
  return (
    <p className="type-body text-secondary">
      {t(isStatus(error, 403) ? "components.usersDenied" : "components.usersUnread")}
    </p>
  )
}

export function ComponentUsers({ id }: { id: string }) {
  const t = useT()
  const read = useQuery(componentUsersQuery(id))
  if (isUnread(read)) return <Unread error={read.error} />
  const users = read.data?.items ?? []
  if (users.length === 0) return null
  return (
    <section aria-labelledby="component-users" className="flex flex-col gap-2">
      <h3 id="component-users" className="type-body font-medium text-main">
        {t("components.users")}
      </h3>
      <Sheet>
        <FoldedRows items={users} limit={5} keyOf={keyOf}>
          {(user) => (
            <div className="flex min-h-14 items-center gap-3 px-5 py-2.5 type-body">
              <div className="flex min-w-0 flex-1 flex-col gap-0.5" translate="no">
                <span className="truncate text-main">{user.name}</span>
                <span className="truncate type-meta text-secondary">{user.namespace}</span>
              </div>
              <UserLink user={user} />
            </div>
          )}
        </FoldedRows>
      </Sheet>
    </section>
  )
}

const words = {
  Deployment: "components.usedBy.services",
  StatefulSet: "components.usedBy.services",
  DaemonSet: "components.usedBy.services",
  CronJob: "components.usedBy.services",
  PersistentVolumeClaim: "components.usedBy.disks",
  Seaweed: "components.usedBy.stores",
} as const

const hasWord = (kind: string): kind is keyof typeof words => kind in words

const wordOf = ({ kind, database }: User) =>
  database
    ? "components.usedBy.databases"
    : hasWord(kind)
      ? words[kind]
      : "components.usedBy.objects"

export function unknownUsers(t: Translate, id: string) {
  return t(
    id === "longhorn" || id === "local-path-provisioner"
      ? "components.unknownDisks"
      : "components.usersUnknown",
  )
}

/** Who uses the component, before it goes; or that nothing tells. */
export function UsedBy({ id }: { id: string }) {
  const t = useT()
  const users = useQuery(componentUsersQuery(id))
  const { data } = users
  if (isUnread(users)) return <Unread error={users.error} />
  if (!data) return null
  if (!data.known) return <p className="type-body text-secondary">{unknownUsers(t, id)}</p>
  const [first] = data.items
  if (!first) return null
  return (
    <Sheet>
      <Entry health="warn" title={t(wordOf(first), data.items.length)}>
        <FoldedRows items={data.items} limit={5} keyOf={keyOf}>
          {(user) => (
            <p className="py-1 break-words text-secondary" translate="no">
              {`${user.namespace}/${user.name}`}
            </p>
          )}
        </FoldedRows>
      </Entry>
    </Sheet>
  )
}
