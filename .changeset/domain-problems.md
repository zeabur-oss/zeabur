---
default: minor
---

# Home and the project page list domains that do not work

A domain without a DNS record, with a record that points elsewhere or with a certificate that failed is now in "Needs attention" on Home and on the project page. Before, only the service's own page told you.

Behind a CDN or a proxy, a domain points elsewhere and still works. Your browser checks such a domain, and Zeabur OSS lists it only when the browser does not reach it either.

When a DNS lookup does not answer, the page says that the project could not be fully checked.
