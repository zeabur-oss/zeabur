---
default: patch
---

# The zeabur-oss skill sends build and sign-in tasks to the Zeabur Builder and Zeabur Identity skills

For builds and for users, passkeys and sign-in clients, the `zeabur-oss` skill now points the agent to the Zeabur Builder and Zeabur Identity skills on GitHub, which hold the rules for those tasks. The agent reads them like a docs page, so you add only `zeabur-oss/zeabur`. Inviting members and giving them projects stays with the Members page of Zeabur OSS.
