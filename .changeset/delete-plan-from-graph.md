---
default: minor
---

# Choose what goes when you delete a service

When you delete a service, the plan offers every Kubernetes Service, route, ConfigMap, Secret and volume that only this service uses, whatever created it: the service form, a template or `kubectl`. Before, Zeabur offered only the objects that carried the service's label or a name that Zeabur gives, and kept the others with the warning that the service did not create them.

Select which objects to delete with the service. The objects Zeabur made for the service are selected; volumes, which hold data, and objects Zeabur did not make are not, as something Zeabur cannot see, such as an app that reads them through the Kubernetes API, may still use them. An object that another service or any other pod uses stays: a pod made with `kubectl run`, or an old pod of another service's rollout. A pod counts as the deleted service's only when its owner chain (Pod → ReplicaSet → Deployment, or Pod → StatefulSet, DaemonSet or Job) leads to it. Objects that Helm, Argo CD, Flux or another object owns stay as before.

In the API, a `delete` change with `owned` takes a `with` list that names the objects to delete. Without `with`, the plan deletes the offered objects Zeabur made, except PersistentVolumeClaims. An offered object that is not selected stays, with the reason `notSelected`. A selected certificate Secret of an Ingress that stays stays too, with the reason `usedByRoute`. If you may not list the project's pods or workloads, a `delete` with `owned` of a workload is refused: Zeabur cannot tell what else uses its objects. A `shared` warning names the pods of no workload that use the object in `pods`. The reason `notMade` is gone.
