---
default: minor
---

# Deploy static websites, and choose the folder they are served from

Railpack builds static websites too, and the form now says so. A folder with only an `index.html`, or a project with Vite, Astro or a Next.js static export, deploys without extra settings and runs with the **Strict** security profile.

When Railpack doesn't find the finished files, enter their folder in **Output folder**, such as `dist`. The field is under **More settings** when you deploy from Git or upload a folder, and in the **Build options** of a service that already exists. Clear it to let Railpack find the folder again. After a change, select **Build again without the cache**.

The guide to deploying from Git says which projects work without settings, and how to send unknown paths to `index.html` or return 404.

In the API, a Build has an `outputDir` field. It holds the output folder when the Build sets it directly, not through a secret.
