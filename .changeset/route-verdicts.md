---
default: patch
---

# Check each domain's certificate and port as they are now

- A domain covered by a wildcard certificate, such as `*.example.com`, is shown with HTTPS.
- After you change a domain, the certificate from before the change no longer counts as issued for it.
- Each Service port a domain sends to is checked. Another port of the same Service no longer decides the result.
- Similar hostnames on one Ingress, such as `a-b.example.com` and `a.b.example.com`, get a certificate and a maintenance page each.
- An attack counts as blocked only when Traefik has asked CrowdSec for its list since. Before that it counts as recorded.
- "Check again" says when the check couldn't be read, instead of that there is still no DNS record.
- When a domain doesn't resolve in the cluster, the response time says so and names what to check.
- A maintenance or error page on a domain whose Ingress can't be read names what couldn't be read, instead of saying that the route doesn't exist.
