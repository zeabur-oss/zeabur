---
default: minor
---

# A server's page shows what runs on it, and prepares it for maintenance

The page of a server lists what is wrong with it and the services that run on it, with how many of their replicas are there and the memory they use.

**Maintain** replaces **Stop scheduling** and **Move replicas off**. It asks whether the replicas stay, which suits a restart, or move to other servers. Before a move, it names the services that stop, and those that cannot move because their volume is only on that server. **End maintenance** lets new replicas in again.

Removing the last server that manages the cluster, or one with volumes that exist nowhere else, needs a second confirmation. After the removal, Zeabur OSS shows the command to run on the machine.
