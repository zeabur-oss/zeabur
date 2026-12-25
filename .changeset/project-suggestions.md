---
default: minor
---

# A shorter list of suggestions

A project's suggestions have a page of their own. It lists what can lose data and what leaves connections open: a database whose data is on no disk, a disk or database without a backup, a project without a rule that limits incoming connections. Each problem is one row with the services it is about, and its button opens the setting where you change it. Nothing is filled in for you.

A suggestion that doesn't apply can be skipped for the whole project, and restored later. What is already broken shows under **Needs attention**.

General advice is gone, such as a missing memory limit, a missing health check or how an autoscaler is set up. `GET /api/v1/projects/{project}/gaps` and `zeaburctl lint` no longer return it. The page of each setting shows what is set.
