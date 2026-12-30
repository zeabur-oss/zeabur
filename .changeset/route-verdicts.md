---
default: patch
---

# Check each domain's certificate and port as they are now

- A domain covered by a wildcard certificate, such as `*.example.com`, is shown with HTTPS.
- After you change a domain, the certificate from before the change no longer counts as issued for it.
- Each Service port a domain sends to is checked. Another port of the same Service no longer decides the result.
- Similar hostnames on one Ingress, such as `a-b.example.com` and `a.b.example.com`, get a certificate each.
