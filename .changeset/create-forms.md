---
default: minor
---

# Deploy from Git, a folder, an image, Compose or a new database on one page

Each way to add a service now opens as a page, like app templates. The form asks for what it needs, **More settings** holds the rest, and **Will be created** beside it lists the result. **Deploy** and **Create** act at once and open the new service's page. When the cluster refuses, the form says why; when something needs your decision, you see the changes and confirm them first. **View YAML** shows every object before you deploy.

- **Git**: Zeabur looks for a `Dockerfile` in a public GitHub repository and uses it with the port it declares, or else Railpack. You can still choose the build method yourself. For other repositories, the form asks. To find the `Dockerfile`, the Zeabur server makes up to two requests to GitHub without credentials.
- **Folder**: the same choice is made from the files you upload.
- **Image**: the name and the version have a field each. A full reference pasted into the name is split for you.
- **Compose**: the file is read as soon as you paste it. **Read file** is gone.
- **Databases and object storage**: tick the services that will use it, and they get the connection details as variables.

In the API, `POST /api/v1/projects/{project}/git/inspect` says whether a public GitHub repository has a `Dockerfile` and which ports it declares.
