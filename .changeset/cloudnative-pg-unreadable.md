---
default: patch
---

# A CloudNativePG object that does not match its definition is shown as unreadable

A CloudNativePG cluster that does not match its definition is now listed as unreadable with the reason, instead of as a database with default values. A scheduled backup or backup that does not match stays in the backups list marked unreadable, and counts for no database and no restore. Deleting a project that holds an unreadable database or backup stops with an error naming it, and `zeaburctl connect` refuses an unreadable database.
