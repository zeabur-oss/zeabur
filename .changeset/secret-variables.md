---
default: patch
---

# Secret variables on the service page

The **Variables** tab shows two sections. **Environment variables** lists the values set on the service and the variables it reads from config files. **Secret variables** lists the variables it reads from secrets, with their values hidden.

In **Edit**, a lock at the end of each row moves the variable into the service's secret `<service>-env` and back. Saving plans the move with the other edits, and creates the secret and connects the service to it when they don't exist yet. A secret variable's value stays hidden: without permission to read secrets, you can type a new value or remove it, but not see the old one. The `.env` view holds only the other variables.

A config file or secret that a service reads in whole now shows each variable it gives: a line names the source, then one row per key, with the value for a config file. A secret's values stay hidden until you show them.
