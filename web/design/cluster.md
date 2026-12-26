# Cluster

## `/cluster`

**Cluster**, tab Overview: how the cluster is, nothing that is set once. Version with an upgrade
pill, needs attention with one row for each server that names everything wrong with it,
suggestions, the Kubernetes API when a check fails. Servers as cards or, to compare many, as a
list; the choice is kept in the browser. Each shows its state in words, address, system, CPU,
memory and disk (what replicas reserve, marked as reserved, when use was not measured; a dash when
unread), a terminal and a menu, and opens its page; above 7 there is a sort, a filter and a bound.
**Add server** opens a drawer with what to prepare and either the commands of Zeatend or a prompt
for an agent, filled in with the person's two SSH addresses; it waits for the new server and then
says what comes next. Project usage: every row is a share of the whole cluster, down to what is
not in use. Node alerts. Projects are Home's. Each section loads alone; a section the person may
not read names the missing rule and copies a ClusterRole.

## `/cluster/servers/$server`

One **server**: what is wrong with it, its CPU, memory, disk and replicas, the services on it
(those outside projects closed), its settings, then its system: memory by part, what is reserved,
versions and address. **Who can use it** asks for services, never for a taint; its review says
which services stop, leave or keep their place, and the YAML and the advanced settings have the
taint. **Labels** offers those of the other servers. **Maintain** asks whether the replicas stay
or move; a move names the services it stops or cannot move and shows its command. During
maintenance the main action is **End maintenance**. A removal that stops the cluster or takes a
service's only volume needs a checkbox, and the command for the machine comes after it.

## `/cluster/events`

**Cluster**, tab Events: the events of the whole cluster, a row for each cause of a service or an
object, said in words with the message below, which opens it. Warnings by default; the project and
the search are in the URL, and only Refresh reads again.

## `/cluster/security`

**Cluster**, tab Security: the services with a finding of Falco or Trivy Operator, worst first,
each a link to its own Security page; whom CrowdSec blocks and why with Unblock, or the latest
attacks, and one row on top only when it does not block; then the ones of the three that can be
installed. A person who may not read the reports sees the missing rules.

## `/cluster/components`

**Cluster**, tab Components: each component under its name and summary in Zeabur Catalog; the
installed ones with their state, the ones that need someone first, then the ones to install by
name. A row opens one drawer with its settings, what uses it and one next step (Install, Update,
Save); Remove asks first. Rare settings, the YAML and the steps are one level down. Reading it
takes an administrator's rights; anyone else sees the missing rules and a ClusterRole to copy.

## `/cluster/settings`

**Cluster**, tab Settings: what an administrator decides once for everyone, as groups of rows in
the order a person sets a cluster up: name, Addresses and HTTPS (new services, certificates,
public address), Deploy from GitHub, notifications, Sign-in, Advanced (address for `kubectl`,
source of the usage history). A row says what is true now and its button opens a drawer; a setting
that could not be read says so and has no button. A person without the rights sees the same rows
without buttons. `/cluster/notifications` and `/cluster/github-app` open their group.
