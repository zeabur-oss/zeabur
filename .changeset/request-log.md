---
default: minor
---

# See each request to a service, and the logs from that moment

The **Logs** tab of a service that others can connect to now has two views: what the application wrote, and the **Requests** that reached it through its domains. Pick failed or slow requests, or search for a method and a path such as `POST /api/checkout`. A request opens to its details and leads to the logs every replica wrote around it, with the lines written during the request highlighted.

On **Usage**, click a point on **Requests**, **Error rate** or **Response time** to see the requests behind it.

The list needs VictoriaLogs and the Traefik that Zeabur installs. Whoever can read a project's log history can read its requests.

The same list is at `GET /api/v1/projects/{project}/services/{kind}/{name}/logs/requests`, and `/logs/history` also takes a `from` and a `to`.
