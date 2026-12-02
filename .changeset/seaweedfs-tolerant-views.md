---
default: patch
---

# SeaweedFS objects read through the fields Zeabur uses

Zeabur now reads SeaweedFS stores, buckets and access keys through the fields it uses. A newer operator that adds a field or a value of an enum no longer makes the object storage page fail. A field of another shape than its CRD gives it leaves out only what needs it, such as the state, the connection or whether deleting a bucket deletes its files, and the store page names the field.
