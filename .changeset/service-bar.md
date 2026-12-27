---
default: patch
---

# One bar at the top of a service says how it stands and what to do next

- The top of a service, a database or an object store shows its state, since when, and its address on every tab. For a service with more than one domain, it also says how many more there are.
- One button is for what comes next: **Open website**, **Roll back** while the service fails after a deployment, **Run now** for a scheduled job, or **Back up now** for a database. While **Roll back** is there, **Open website** is in the ⋯ menu. On a phone, the domain opens the website, and **Run now** and **Back up now** are in the ⋯ menu.
- The bar shows only what you may do. A person who may only view a project sees no **Restart** there.
- **Update image**, **Rebuild** and **Rename** are in the ⋯ menu. The **View logs** button is gone from the healthy state, since **Logs** is a tab.
- The tabs of a service, the cluster, the members and a project's data are underlined. On a narrow window, a service's tabs lose their icons before they scroll.
- A database or an object store that is being created, scaled or updated says **Rolling out**, as a service does. It said **Starting** even while its replicas were ready.
