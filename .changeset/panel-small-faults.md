---
default: patch
---

# Forms and lists in the panel match what the cluster does

* The network tab calls a service open only when every service and address may reach it. A rule on the side of a sender counts too.
* A list of objects or events that could not be read says so instead of saying that there are none.
* Variables pasted in the form of a new service and in the build settings are read as in the variables editor, so a comment after a value is not part of the value.
* Disconnecting a database keeps a variable that only mentions the name of the connection's variable as text, such as `$$(DATABASE_URL)`.
* The variables of a container that runs before the service starts are no longer offered for editing, because the plan does not change them.
* When the cluster has no default storage class, the forms for a disk, a database and an object store ask for one before they create anything.
* The use of a disk is that of the disk itself, not of another one with a similar name.
* A template added while the YAML editor is still loading shows in the editor.
* The form for a Git service refuses an address with a user name or password in it, and the address of a repository is sent in the body of the request.
* The value that you type for a hidden key of a secret stays covered until you show it, and choosing a key of a secret reads only the names of its keys.
* The login for a registry is forgotten when the form closes.
