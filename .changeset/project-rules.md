---
default: minor
---

# Objects in a project stay inside the project

The chart installs admission policies for the objects in a project. They refuse a Service with `externalIPs` or with a load balancer port that your servers use themselves, a Traefik Middleware that runs a plugin or sends requests to another address, a route that names an object of another namespace, and a `system-` priority class. The message says what to use instead.

What is already in a project keeps running, and you can still edit it. `zeaburctl doctor` lists the objects that a member could not create now. Anyone who can manage the project's namespace, such as a cluster administrator, can still create these objects. To reserve more ports of your servers, add them to `projectRules.reservedLoadBalancerPorts`.
