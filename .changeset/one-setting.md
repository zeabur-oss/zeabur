---
default: patch
---

# A change of one replica setting leaves the others as they are

- Changing the smallest or the largest number of replicas no longer writes the hours and the other triggers again, so a trigger that someone else changed in the meantime stays.
- Changing the hours or the smallest number no longer lowers a largest number that was set outside Zeabur.
- Changing CPU or memory no longer sets the number of replicas back when someone else changed it in the meantime.
- The number of replicas can be edited once it is known whether hours or other triggers set it.
