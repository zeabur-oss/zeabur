import { createRouter } from "@tanstack/react-router"
import {
  pageViewTransition,
  viewTransitionTypes,
} from "@zeabur-oss/design-system/components/page-transition"

import { RouteError, RoutePending } from "@/components/route-states"
import { route as account } from "@/routes/account.route"
import { route as clusterBackups } from "@/routes/cluster/backups.route"
import { route as clusterDisks } from "@/routes/cluster/disks.route"
import { route as clusterEvents } from "@/routes/cluster/events.route"
import { route as components } from "@/routes/cluster/components.route"
import {
  continueRoute as gitHubAppContinue,
  route as gitHubApp,
} from "@/routes/cluster/github-app.route"
import { route as cluster } from "@/routes/cluster/layout.route"
import { route as clusterNotifications } from "@/routes/cluster/notifications.route"
import { route as clusterOverview } from "@/routes/cluster/page.route"
import { route as clusterSecurity } from "@/routes/cluster/security.route"
import { route as clusterServer } from "@/routes/cluster/server.route"
import { route as clusterSettings } from "@/routes/cluster/settings.route"
import { route as database } from "@/routes/database/page.route"
import { route as home } from "@/routes/home.route"
import { route as apiTokens } from "@/routes/api-tokens.route"
import { route as connectedApps } from "@/routes/connected-apps.route"
import { route as members } from "@/routes/members.route"
import { route as objectStorage } from "@/routes/object-storage/page.route"
import { route as problem } from "@/routes/problem.route"
import { route as createForm } from "@/routes/project/create-form.route"
import { route as createObjects } from "@/routes/project/create.route"
import { route as createService } from "@/routes/project/create-service.route"
import { route as changes } from "@/routes/project/changes.route"
import { route as suggestions } from "@/routes/project/suggestions.route"
import { route as data } from "@/routes/project/data-page.route"
import { route as createTemplate } from "@/routes/project/create-template.route"
import { route as objects } from "@/routes/project/objects.route"
import { route as project } from "@/routes/project/page.route"
import { route as projectMembers } from "@/routes/project/members.route"
import { route as projectSettings } from "@/routes/project/settings.route"
import { route as projects } from "@/routes/projects.route"
import { rootRoute } from "@/routes/root"
import { route as service } from "@/routes/service/page.route"
import { route as settings } from "@/routes/settings.route"

// Routes are defined in code; each page's component loads on first visit, so the first page load
// carries only the shell (scripts/ui-budget.sh).
//
//   /                                          Home: what needs you, grouped by where it comes
//                                              from, then the projects
//   /cluster                                   the cluster: version, attention, servers, usage
//   /cluster/disks                             every disk and each server's room, filtered in the URL
//   /cluster/events                            the cluster's Kubernetes events, filtered in the URL
//   /cluster/backups                           Velero's backups: where they go, the schedule, each
//                                              run
//   /cluster/security                          the services with a finding, the attacks blocked,
//                                              and what can be installed to check for them
//   /cluster/components                        installed components and the catalogue
//   /cluster/github-app                        where GitHub sends the browser back after making
//                                              the App; opens Settings (?project=… offers the way
//                                              back to that project's Git form)
//   /cluster/github-app/continue               sends the App's manifest to GitHub (?state=…); the
//                                              server lets this page's forms go to GitHub
//   /cluster/servers/$server                   one server: what is wrong, what runs on it
//   /cluster/settings                          what is set up once, one long page with #anchors:
//                                              name, sign-in, domains, addresses, certificates,
//                                              GitHub, notifications, usage history
//   /projects                                  every project and namespace
//   /projects/$project                         the project: its problems, then its services as a
//                                              map or a list (?view=map|list, ?service=… quick look)
//   /projects/$project/settings                Settings: the project's details,
//                                              and where its alerts go
//   /projects/$project/data                    the project's data: its disks
//   /projects/$project/settings/members        who can use the project, and with which API tokens
//   /projects/$project/changes                 who changed what, by day; ?service=Kind/name
//   /projects/$project/suggestions             settings the services lack; ?service=Kind/name
//   /projects/$project/objects                 Kubernetes objects by service, ?of=group/Kind/name
//                                              the map of one, ?object=… a YAML, ?view=kinds the
//                                              list by kind
//   /projects/$project/create                  every way to deploy a service, with one search
//   /projects/$project/create/template/$template
//                                              the form that deploys or upgrades a template
//   /projects/$project/create/yaml             objects written as YAML, created through a plan
//   /projects/$project/services/$kind/$name    one service: ?tab=logs|deployments|networking|
//                                              variables|settings (Overview when absent), Logs
//                                              with ?source=requests|events, the Security page
//                                              (?mode=findings), and Settings' parts as #anchors
//   /projects/$project/databases/$engine/$name one database an operator runs: ?tab=logs|
//                                              connection|backups|files|settings (Overview when
//                                              absent), its events (?tab=logs&source=events)
//   /projects/$project/object-storage/$name    one object store: ?tab=logs|connection|files|
//                                              settings, Files with ?bucket= and ?prefix=
//   /settings                                  personal preferences: language and theme
//   /account                                   your account: who you are, your role in each
//                                              project, a link to manage how you sign in
//   /members                                   everyone Zeabur Identity signs in: invite, setup
//                                              links, reset, remove
//   /members/tokens                            the API tokens of scripts and CI: create, renew,
//                                              access, delete
//   /members/apps                              the apps members sign in to: connect, edit,
//                                              replace the secret, disconnect
//   /problems/$kind                            what one kind of problem means, and what to do
//

export const router = createRouter({
  routeTree: rootRoute.addChildren([
    home,
    cluster.addChildren([
      clusterOverview,
      clusterEvents,
      clusterDisks,
      clusterBackups,
      clusterNotifications,
      clusterServer,
      clusterSettings,
      components,
      clusterSecurity,
      gitHubApp,
      gitHubAppContinue,
    ]),
    projects,
    project,
    data,
    changes,
    suggestions,
    objects,
    createService,
    createTemplate,
    createForm,
    createObjects,
    projectSettings,
    projectMembers,
    service,
    database,
    objectStorage,
    settings,
    account,
    members,
    apiTokens,
    connectedApps,
    problem,
  ]),
  defaultPreload: "intent",
  defaultPreloadStaleTime: 0,
  defaultViewTransition: viewTransitionTypes() ? pageViewTransition : false,
  defaultPendingComponent: RoutePending,
  defaultErrorComponent: RouteError,
  scrollRestoration: true,
})

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router
  }
}
