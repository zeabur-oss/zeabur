---
default: patch
---

# A MariaDB backup restores also when the last scheduled one failed

A new MariaDB database made from a backup stayed at "Restoring backup" until the backup schedule had run and worked, also when you chose a backup that had finished. It now starts right away. A backup you start yourself and a restore also use the same S3 keys and CA certificate as the schedule.
