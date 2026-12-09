---
default: patch
---

# Secret variables on the service page

The **Variables** tab shows two sections. **Environment variables** lists the values set on the service and the variables it reads from config files. **Secret variables** lists the variables it reads from secrets, with their values hidden.

**Add secret variable** takes `NAME=value` lines and puts them in the service's secret `<service>-env`. Zeabur creates the secret and connects the service to it when they don't exist yet. Only people with permission to read secrets can show the values.

A config file or secret that a service reads in whole now shows each variable it gives: a line names the source, then one row per key, with the value for a config file. A secret's values stay hidden until you show them.
