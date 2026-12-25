---
default: patch
---

# Only the newest setup link of a member works

When two admins created a setup link for the same member at the same time on the **Members** page, both links worked for up to 7 days. Now only the link created last works. If Zeabur OSS couldn't end an older link, it says that the older link may still work, instead of reporting success.
