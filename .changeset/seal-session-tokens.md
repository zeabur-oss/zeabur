---
default: patch
---

# Your sign-in tokens stay encrypted between requests

The server keeps your tokens encrypted in memory. The key comes from the session cookie in your browser, and the server does not keep it.
