# Shell

- **Everyday comes first and alone.** The sidebar leads with Home and Projects; Cluster, Members
  and Settings are in a Manage group after them.

## Frame

The frame is the design system's (`AppFrame`, `FrameSidebar`, `Sidebar`): the navigation drawer
beside the page, which scrolls on its own. There is no top bar and no breadcrumb.

- **Sidebar**: the logo; the search row (`SidebarSearch`, ⌘K); Home and Projects, then Cluster,
  Members and Settings under Manage; at the foot, the context chip (`ContextChip`): the cluster,
  who is signed in, and "Admin until 14:05" while admin rights are in use. Its menu links your
  Account and the cluster and holds Use or Drop admin rights, the language, the theme, and Sign
  out where people sign in.

- **Terminal dock** (`Dock`): the terminals live under the page, beside the sidebar, and outlive
  every page and service change: a terminal keeps its connection and what it printed until its tab
  closes. It has one header row: the tabs, then the shown terminal's replica, Reconnect and Hide.
  Below it is only the screen, a centered message when no terminal can open, or, once a shell is
  over, one bar under what it printed with why and Reopen. A Terminal row at the sidebar's foot
  (Ctrl+\` anywhere, also from inside a terminal; a backtick alone still types) shows or hides it;
  ⌘K has Show terminal too. Its tabs are a tab list: a service's shell (named by the service, and
  the container when the replica has several), its debug container when the image has no shell,
  and the project's kubectl terminal ("kubectl shop"); Delete or × closes one, and closing the
  last kubectl terminal leaves its pod to the server's grace period. A service's terminal opens
  from its replica's row in the header's list, its Logs tab, a diagnosis or ⌘K; the kubectl one
  from ⌘K or the empty dock, through its plan the first time and on the running pod after. A
  cluster administrator's root terminal on a server ("Server vps-1") opens at one press, from the
  server's card, its page or **Servers** in the dock's list, which is chosen already where no
  project is open. `zeaburctl ui` shows the command for it to copy instead. Zeabur Desktop has no
  dock: every terminal opens in the person's own terminal app, with a toast for what they have to
  know. The empty dock lists the person's running kubectl terminals in the project, to open again
  after a reload or stop. A terminal closed by its credential's expiry (4000) or idleness (4001)
  keeps its tab, says why and offers Reopen on the same screen; nothing folds the dock but the
  person. Its height is dragged at its top edge or moved with the arrow keys there, and kept per
  viewer. Folded, with terminals open, it is a bar: how many, and when the first credential among
  them expires. Escape inside a terminal is the program's; elsewhere in the dock it folds it. On a
  phone the dock is a sheet over the whole screen. Its code (xterm.js) loads the first time it
  opens.
- **Phones** (below `md`): a header (menu, logo, search) above the page; the menu opens the
  sidebar (global or the project's) in a sheet from the left.
- **⌘K palette**: projects, services, pods (their logs), domains, verbs for each service (open its
  logs or its terminal in the dock, edit its variables, see its changes; matched in English too),
  a few actions (the kubectl terminal, show or hide the dock), recent items. Enter while an IME is
  composing does nothing.

## Debug and kubectl terminals

A container with no shell offers a debug terminal: Open debug terminal plans an ephemeral
container with a shell beside the app (the review says it stays until the replica is replaced),
waits for it, and attaches, in the same dock tab; a running one is reopened without a review. A
project whose cluster lets Zeabur OSS hand over the person's credentials has a kubectl terminal in
the dock (an old `/projects/:p/terminal` link opens the project with it): a pod with kubectl and
helm acting as the signed-in person, planned first (the review says whose rights it has, how long
the credential lasts and that others with exec rights in the namespace can use it), listed with
Open and Stop, and ended when the credential expires. Running locally, none is offered.
