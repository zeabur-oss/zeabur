---
default: minor
---

# Connect to a database or object storage from the internet

**See connection details** on a database and **Overview** of object storage have a new part, **From the internet**. It opens the database or the storage on a port of your choice, shows the IP address, port and connection string to use, and closes it again. Closing it turns away new connections; a client already connected stays until it disconnects. Everything stays closed until you open it, and a database without a password or storage without access keys can't be opened.

On K3s, RKE2 and KubeSolo you can allow only some IP addresses. On other clusters the form says to limit them in the cloud provider's firewall. MongoDB and MariaDB with more than one replica can't be opened, because their address doesn't always lead to the primary.
