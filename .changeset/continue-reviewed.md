---
default: patch
---

# Apply the rest sends what you reviewed

When an apply stops halfway, **Apply the rest** now sends the changes that are left exactly as you reviewed them, with no second review. If the answer to a change was lost, Zeabur OSS reads that object first. If something was changed by somebody else in the meantime, it is not overwritten and **Review again** makes a new plan. An object that was created and then deleted by somebody else is no longer created again.
