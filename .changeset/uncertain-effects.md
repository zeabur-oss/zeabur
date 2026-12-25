---
default: patch
---

# A change that stops part way says what was done

When the cluster refuses one object of a change, or the connection drops before it answers, a window lists what was created, changed or asked to be deleted, what was refused, and what was not started. An object whose answer was lost is marked as uncertain, not as failed. **Review what is left** reads the cluster again and says whether that change arrived, whether the object is as it was, or that there is no way to tell. Nothing is sent again until you confirm.
