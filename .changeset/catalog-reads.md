---
default: patch
---

# A read that failed is no longer shown as an answer

- When a new release of Zeabur Catalog comes out, pages no longer wait while Zeabur OSS downloads it. They show the release Zeabur OSS already has, and the new one appears after the download.
- When Zeabur OSS couldn't read Zeabur Catalog, the templates page says so. It used to say that there are no templates.
- A cluster without internet access keeps its components after a restart, even if the first read of the stored Zeabur Catalog fails.
- When the cluster doesn't say who you are, Zeabur OSS doesn't reset an account or remove a passkey, because it could be your own.
- Zeabur OSS checks that Zeabur Builder is installed before you create the GitHub App, not after.
