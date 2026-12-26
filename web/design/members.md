# Members and accounts

## `/projects/:p/settings/members`

**Members** of one project, opened from its settings: each person with their role here and last
sign-in, administrators included, then the API tokens that can use the project. Add member picks a
member and a role, or starts an invitation with this project chosen. A row opens the same drawer
as on Members.

## `/members`

**Members**, one line each: name, access (administrator, or the role in which projects), last
sign-in; administrators first, a filter from 11. A person who cannot sign in yet says so in their
row with the state of their link; those with no link that works are also in a notice at the top
with Create link. A member opens in one drawer: access, how they sign in, a new link, a reset
after a lost device (removes every way to sign in and the sessions first), and Remove. A change of
access and an invitation are reviewed in that same drawer; reset and Remove confirm with the cost
first. A new link is shown once, and closing before it is copied asks first. Every write is the
person's own Kubernetes request; without Zeabur Identity, one line says so.

## `/members/tokens`

**API tokens**, the second tab of Members: the first to expire first, each with its access and
end; an expired one has Renew on its row. A token opens in one drawer: when it ends and its
renewal, where its rights differ from its roles as the cluster answers it (only when they do, in
the warning colour), its access, and Delete, each with what happens to the programs that use it. A
new token needs a project. Once issued it is shown once, as a kubeconfig to copy or download or as
the parts of a request; the page asks for the API address when no administrator has set it, and
closing before a copy asks first. The tab opens without Zeabur Identity and for a person who may
not read the members.

## `/account`

**Account**, from the context chip's menu: who you are (name, user name, role, Kubernetes user),
your passkeys (rename; remove, never the last; Add a passkey opens your own one-time setup link in
a new tab), a nudge for a backup when there is one passkey, and linked accounts. Signed in from a
kubeconfig, one line says there is nothing to manage.

## `/settings`

The person's own page: their account (name, how they sign in, the Kubernetes user name and groups
one click away), the projects they can use with the role and what it can do (one line for an
administrator, a filter from 11), how to connect from a terminal, and last language, theme and
time zone. The account menu also names the Zeabur version and Zeabur Catalog commit.
