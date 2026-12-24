---
default: minor
---

# Home and the project page list domains that do not work

A domain without a DNS record, with a record that points elsewhere or with a certificate that failed is now in "Needs attention" on Home and on the project page. Before, only the service's own page told you.

A domain can still work when the cluster finds no DNS record or one that points elsewhere: it may be behind a CDN or a proxy, or only your own network may know the name. Your browser tries such a domain over HTTPS, and Zeabur OSS lists it only when the browser does not reach it either. The service's page follows the same rule.

When a DNS lookup does not answer, the page says that the project could not be fully checked.
