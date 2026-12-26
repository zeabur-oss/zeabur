---
default: minor
---

# A service's Overview says whether it is used and whether it works

- **Overview** starts with three numbers for the kind of service. A public service shows its requests, error rate and response time, each with a chart that marks every deployment. A service that scales with a queue shows the waiting work, a scheduled job its last runs, a database or object storage its disk, and any other service its restarts, memory and CPU.
- Without request data, the response time comes from the domain's regular check, or from one request sent when you open the page. A number that can't be read says so and never shows 0.
- A failing service says in one line what happened, such as **Image updated**, and shows the error rate of the last hour with its latest log lines. **See the diagnosis** opens the cause and what to do.
- **Security** is on the page only when something was found: suspicious actions, secrets and vulnerabilities in the image, and attacks that CrowdSec saw on the service's domains. Attacks need Traefik's access log in JSON, as the Traefik that Zeabur OSS installs writes it.
- **Service details** shows what the last deployment changed, with a variable's old and new value where it is not a secret.

In the API, the runs of a CronJob come with the time of its next run (`nextAt`).
