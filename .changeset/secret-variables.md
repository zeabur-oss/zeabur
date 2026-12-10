---
default: patch
---

# Secret variables on the service page

The **Variables** tab shows two sections. **Environment variables** lists the values set on the service and the variables it reads from config files. **Secret variables** lists the variables it reads from secrets, with their values hidden.

In **Edit**, the lock at the end of a row moves the variable's value into a secret: one of the project's secrets, or a new one you name. The variable keeps its place in the service and reads the value from that key, so it still takes effect over the same name in sources read in whole. Saving plans the key's value with the other edits, and creates the secret when it doesn't exist yet. Click the lock again to move the value back. A row that reads a key of a config file or secret shows that source under its value. A secret's value stays hidden: without permission to read secrets, you can type a new value or remove the variable, but not see the old one. The `.env` view holds only the variables kept on the service.

A config file or secret that a service reads in whole now shows each variable it gives: a line names the source, then one row per key, with the value for a config file. A secret's values stay hidden until you show them.

When the same name comes from more than one source, the variables that don't take effect are crossed out, with the source that wins.
