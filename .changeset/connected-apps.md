---
default: minor
---

# Let members sign in to other apps with Zeabur, from the Members page

**Members** has a new tab, **Connected apps**. A cluster administrator connects an app such as Grafana or Argo CD there: enter its name and its sign-in address, then copy the issuer URL, the client ID and the client secret into the app. The secret is shown once, and you can replace it later.

An app can't act on the cluster unless you turn on **Can act on the cluster**. The list shows which apps can.
