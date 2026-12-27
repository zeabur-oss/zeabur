import { Section } from "@zeabur-oss/design-system/components/section"
import { StatusDot } from "@/components/status"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Card } from "@zeabur-oss/design-system/components/card"
import { FoldedRows } from "@/components/folded"
// What uses an installed component: the services, databases, disks and object stores.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import { isUnread, type Schemas } from "@/api/client"
import { componentUsersQuery } from "@/api/queries"

import { useT } from "@/i18n"
import { claimObjectLink, databaseLink, objectStorageLink, serviceLink } from "@/lib/place"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"

type User = Schemas.ComponentUser

const keyOf = ({ namespace, kind, name }: User) => `${namespace}/${kind}/${name}`

const linkClass = buttonVariants({ variant: "ghost", className: "-me-3" })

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

function Unread() {
  const t = useT()
  return <p className="type-body text-secondary">{t("components.usersUnread")}</p>
}

export function ComponentUsers({ id }: { id: string }) {
  const t = useT()
  const read = useQuery(componentUsersQuery(id))
  if (isUnread(read)) return <Unread />
  const users = read.data?.items ?? []
  if (users.length === 0) return null
  return (
    <Section level={3} id="component-users" title={t("components.users")}>
      <Card>
        <FoldedRows items={users} limit={5} keyOf={keyOf}>
          {(user) => (
            <ListRow
              translate="no"
              title={user.name}
              description={user.namespace}
              actions={<UserLink user={user} />}
            />
          )}
        </FoldedRows>
      </Card>
    </Section>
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

/** Who uses the component, before it goes; or that nothing tells. */
export function UsedBy({ id }: { id: string }) {
  const t = useT()
  const users = useQuery(componentUsersQuery(id))
  const { data } = users
  if (isUnread(users)) return <Unread />
  if (!data) return null
  if (!data.known) return <p className="type-body text-secondary">{t("components.usersUnknown")}</p>
  const [first] = data.items
  if (!first) return null
  return (
    <Card>
      <ListRow
        as="div"
        leading={<StatusDot health="warn" />}
        title={t(wordOf(first), data.items.length)}
        description={
          <FoldedRows items={data.items} limit={5} keyOf={keyOf}>
            {(user) => <ListRow translate="no" title={`${user.namespace}/${user.name}`} />}
          </FoldedRows>
        }
      />
    </Card>
  )
}
