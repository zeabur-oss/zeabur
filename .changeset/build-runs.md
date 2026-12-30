---
default: major
---

# Build again without the cache, and a build is one `BuildRun`

**Build again without the cache** is in the menu beside **Build again**. It rebuilds every layer, and with **Write a Dockerfile with AI** it writes a new Dockerfile. It replaces the switch **Plan again on every build**.

- **Build again** creates a `BuildRun`, and so does each folder uploaded in the panel or with `zeaburctl up`. An upload that stops no longer leaves the service waiting. A developer can do this, a viewer can't.
- When Zeabur Builder or the registry is gone, a deleted `Build` stays. The project page lists it with **Finish deletion**.
- The details link of a GitHub check opens the service in Zeabur OSS.

**Update Zeabur Builder to 0.5.0** right after this upgrade. Until then, **Build again** and folder uploads don't work. See [Update Zeabur Builder](https://oss.zeabur.com/docs/zeabur/upgrade/notes#update-zeabur-builder).
