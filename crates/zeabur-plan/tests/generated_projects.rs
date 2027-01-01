//! Which objects belong to a service or a database, and what its deletion takes, on generated
//! projects whose objects share names. Two rules, each stated from the `uid`, the
//! `ownerReferences` and the labels of the objects, without the code under test:
//!
//! 1. A deletion takes nothing of somebody else ([`tests::Deletion::may_take`]).
//! 2. A name is not an identity: what belonged to an object that is gone does not belong to a new
//!    one with its name.
//!
//! Every run draws the same projects. `PROPTEST_RNG_SEED=<number>` draws others and
//! `PROPTEST_CASES=<number>` draws more. A failure prints the smallest project that still fails:
//! `Secret/db/2` is the Secret `db` that is there, and `Secret/db/1` an earlier one that is gone.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    clippy::enum_glob_use,
    clippy::wildcard_enum_match_arm,
    reason = "tests build JSON fixtures; the kinds read better without their type"
)]

#[cfg(test)]
mod generated;

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use Kind::*;
    use proptest::prelude::*;
    use proptest::strategy::ValueTree as _;
    use proptest::test_runner::{RngSeed, TestRunner};
    use zeabur_graph::placement::{Input as MapInput, place};
    use zeabur_graph::{evidence, pods_of, workloads};
    use zeabur_model::RelationKind;
    use zeabur_plan::{Change, Input, ObjectName, PlanRequest, Reads, Warning, Write, plan};

    use super::generated::{Id, Kind, Label, NAMES, Name, Object, Project, project, resource};

    fn config() -> ProptestConfig {
        let given = ProptestConfig::default();
        ProptestConfig {
            cases: std::env::var_os("PROPTEST_CASES").map_or(2048, |_| given.cases),
            rng_seed: match given.rng_seed {
                RngSeed::Random => RngSeed::Fixed(2540),
                seed @ RngSeed::Fixed(_) => seed,
            },
            failure_persistence: None,
            ..given
        }
    }

    /// The objects that the plan of the deletion deletes, and those it says go with them. `None`
    /// for an object that its controller would make again, which is not deleted.
    fn taken(project: &Project) -> Option<Vec<&Object>> {
        let read = project.read();
        let Id { kind, name, .. } = &project.deleted;
        let change = Change::Delete {
            resource: resource(*kind),
            name: name.clone(),
            resource_version: None,
            uid: None,
            owned: kind.is_workload() || kind.is_database(),
            with: project.chosen.as_ref().map(|chosen| {
                let named = |(kind, name): &Name| ObjectName {
                    kind: kind.wire(),
                    name: name.clone(),
                };
                chosen.iter().map(named).collect()
            }),
        };
        let reads = Reads {
            objects: &read.objects,
            made: Some(&read.made),
            owners: &read.snapshot.owners,
            ..Reads::default()
        };
        let input = Input {
            http_routes: &read.http_routes,
            reads: &reads,
            ..Input::new(&read.snapshot, "2026-10-15T00:00:00Z")
        };
        let request = PlanRequest {
            changes: vec![change],
        };
        let plan = match plan(input, &request) {
            Ok(plan) => plan,
            Err(refusal) if refusal.code == "owned_by_controller" => return None,
            Err(refusal) => panic!("{refusal}"),
        };
        let mut names: BTreeSet<(String, String)> = BTreeSet::new();
        for object in plan.objects {
            assert!(matches!(object.write, Write::Delete { .. }));
            names.insert((object.target.kind, object.target.name));
        }
        for warning in plan.warnings {
            if let Warning::DeletesDependents { dependents, .. } = warning {
                names.extend(dependents.into_iter().map(|o| (o.kind, o.name)));
            }
        }
        let find = |(kind, name): (String, String)| {
            let mut objects = project.objects.iter();
            objects
                .find(|o| o.id.kind.wire() == kind && o.id.name == name)
                .unwrap_or_else(|| panic!("there is no {kind} {name}"))
        };
        Some(names.into_iter().map(find).collect())
    }

    /// A deletion of a project's object, and all that it takes.
    struct Deletion<'a> {
        project: &'a Project,
        taken: &'a [&'a Object],
    }

    impl Deletion<'_> {
        /// Rule 1: `object` is the deleted one, goes with its owners, was made for the deleted one
        /// or was chosen in the review.
        fn may_take(&self, object: &Object) -> bool {
            object.id == self.project.deleted
                || self.owners_go(object)
                || self.is_disk_of_database(object)
                || (self.is_made_for_deleted(object) || self.is_chosen(object))
                    && !self.is_used_by_another(object)
        }

        fn takes(&self, id: &Id) -> bool {
            self.taken.iter().any(|o| o.id == *id)
        }

        /// By uid: an owner goes, and no other owner is left.
        fn owners_go(&self, object: &Object) -> bool {
            let left = object
                .owners
                .iter()
                .all(|o| self.takes(o) || self.project.get(o).is_none());
            left && object.owners.iter().any(|o| self.takes(o))
        }

        /// By label. A label never takes a disk.
        fn is_made_for_deleted(&self, object: &Object) -> bool {
            object.id.kind != PersistentVolumeClaim
                && (is_labelled_for(object, &self.project.deleted)
                    || self.is_filled_for_route(object)
                    || self.is_limit_of_deleted(object))
        }

        /// By the name that Zeabur gives the egress limit of a workload.
        fn is_limit_of_deleted(&self, object: &Object) -> bool {
            let Id { kind, name, .. } = &self.project.deleted;
            kind.is_workload()
                && object
                    .id
                    .has_name(&(NetworkPolicy, format!("{name}-egress-limit")))
                && object.label == Some(Label::Zeabur)
        }

        /// By the annotation of cert-manager: it filled the Secret for a route that goes.
        fn is_filled_for_route(&self, object: &Object) -> bool {
            let name = &object.id.name;
            object.label == Some(Label::CertManager(name.clone()))
                && self.taken.iter().any(|route| {
                    route.id.kind == Ingress && route.names.contains(&(Secret, name.clone()))
                })
        }

        fn is_chosen(&self, object: &Object) -> bool {
            let mut chosen = self.project.chosen.iter().flatten();
            chosen.any(|name| object.id.has_name(name))
        }

        /// A StatefulSet of a deleted database goes, and the disk is the one Kubernetes gives its
        /// replica, or one that a pod of it still has from before it was scaled down.
        fn is_disk_of_database(&self, disk: &Object) -> bool {
            let name = &disk.id.name;
            let is_mounted = |set: &Object| {
                self.project.objects.iter().any(|pod| {
                    pod.owners.contains(&set.id)
                        && pod.names.contains(&(PersistentVolumeClaim, name.clone()))
                })
            };
            self.project.deleted.kind.is_database()
                && disk.id.kind == PersistentVolumeClaim
                && self.taken.iter().any(|set| {
                    set.id.kind == StatefulSet
                        && (*name == format!("storage-{}-0", set.id.name)
                            || *name == format!("storage-{}-1", set.id.name) && is_mounted(set))
                })
        }

        /// Another service uses what a service was deleted with, or another database what a
        /// database was.
        fn is_used_by_another(&self, object: &Object) -> bool {
            let objects = &self.project.objects;
            let mut others = objects.iter().filter(|o| !self.takes(&o.id));
            if self.project.deleted.kind.is_database() {
                others.any(|o| o.id.kind.is_database() && self.is_of_database(object, o))
            } else {
                // Zeabur limits the pods of a workload, so a pod on its own does not keep a limit.
                let is_user = |o: &Object| {
                    o.id.kind.is_workload() || o.id.kind == Pod && object.id.kind != NetworkPolicy
                };
                others.any(|o| is_user(o) && self.is_of_service(object, o))
            }
        }

        /// `user`, a workload or a pod, names `object`, `object` selects its pods, or `object` is
        /// a route to such a Service or the certificate of one.
        fn is_of_service(&self, object: &Object, user: &Object) -> bool {
            let name = (object.id.kind, object.id.name.clone());
            let selects = |o: &Object| o.names.contains(&(Pod, user.app.clone()));
            let routes = |route: &Object| {
                matches!(route.id.kind, Ingress | HTTPRoute)
                    && self.project.objects.iter().any(|service| {
                        service.id.kind == Service
                            && selects(service)
                            && route.names.contains(&(Service, service.id.name.clone()))
                    })
            };
            let serves = |route: &Object| {
                object.id.kind == Secret && routes(route) && route.names.contains(&name)
            };
            user.names.contains(&name)
                || selects(object)
                || routes(object)
                || self.project.objects.iter().any(serves)
        }

        /// `database` names `object`, or its operator reads it, or such an object names it.
        fn is_of_database(&self, object: &Object, database: &Object) -> bool {
            let name = (object.id.kind, object.id.name.clone());
            let operates = |o: &Object| {
                is_labelled_for(o, &database.id)
                    && matches!(
                        (o.id.kind, database.id.kind),
                        (ScheduledBackup, Cluster)
                            | (BackupPolicy, MySQLCluster)
                            | (Backup, MariaDB)
                    )
            };
            let mut objects = self.project.objects.iter();
            database.names.contains(&name)
                || operates(object)
                || objects.any(|o| operates(o) && o.names.contains(&name))
        }
    }

    /// The label of what Zeabur makes for `root`.
    fn made_for(root: &Id) -> Option<Label> {
        let name = root.name.clone();
        match root.kind {
            Seaweed => Some(Label::ObjectStorage(name)),
            kind if kind.is_database() => Some(Label::Database(name)),
            kind if kind.is_workload() => Some(Label::Service(name)),
            _ => None,
        }
    }

    fn is_labelled_for(object: &Object, root: &Id) -> bool {
        object.label.is_some() && object.label == made_for(root)
    }

    /// Whether the owners of `object`, by uid, lead to `root`.
    fn is_owned(project: &Project, object: &Object, root: &Id) -> bool {
        object.owners.iter().any(|owner| {
            owner == root
                || project
                    .get(owner)
                    .is_some_and(|owner| is_owned(project, owner, root))
        })
    }

    /// The pods that Zeabur shows under the workload that the project deletes.
    fn shown_pods(project: &Project) -> BTreeSet<String> {
        let read = project.read();
        workloads(&read.snapshot)
            .into_iter()
            .filter(|w| {
                w.kind().as_str() == project.deleted.kind.wire() && w.name() == project.deleted.name
            })
            .flat_map(|w| pods_of(&read.snapshot, w))
            .map(|pod| pod.name)
            .collect()
    }

    /// The objects that the map says something owns, each with its owner.
    fn owned_on_map(project: &Project) -> BTreeSet<[(String, String); 2]> {
        let read = project.read();
        let map = place(&MapInput {
            snapshot: &read.snapshot,
            http_routes: &read.http_routes,
            declarations: &[],
            read_kinds: &BTreeSet::new(),
        });
        let mut owned = BTreeSet::new();
        for placed in map.objects {
            for root in placed.roots {
                if root.rule == Some(RelationKind::Owner) && root.through.is_none() {
                    owned.insert(
                        [&placed.object, &root.object].map(|o| (o.kind.clone(), o.name.clone())),
                    );
                }
            }
        }
        owned
    }

    proptest! {
        #![proptest_config(config())]

        /// Rule 1.
        #[test]
        fn a_deletion_takes_nothing_of_somebody_else(project in project()) {
            let taken = taken(&project).unwrap_or_default();
            let deletion = Deletion { project: &project, taken: &taken };
            for object in &taken {
                prop_assert!(deletion.may_take(object), "{object:?} belongs to somebody else");
            }
        }

        /// Rule 2.
        #[test]
        fn what_belonged_to_an_object_does_not_belong_to_a_new_one_with_its_name(
            project in project()
        ) {
            let old = &project.deleted;
            let of_old: Vec<&Object> = project
                .objects
                .iter()
                .filter(|o| is_owned(&project, o, old))
                .collect();
            let new = project.replaced();

            let pods: BTreeSet<String> = of_old
                .iter()
                .filter(|o| o.id.kind == Pod)
                .map(|o| o.id.name.clone())
                .collect();
            if old.kind.is_workload() {
                prop_assert_eq!(shown_pods(&project), pods);
                prop_assert_eq!(shown_pods(&new), BTreeSet::new());
            }

            let root = (old.kind.wire(), old.name.clone());
            for [object, owner] in owned_on_map(&new) {
                prop_assert!(owner != root, "{object:?} is on the map under the new {root:?}");
            }

            let taken = taken(&new).unwrap_or_default();
            let deletion = Deletion { project: &new, taken: &taken };
            for object in &taken {
                prop_assert!(deletion.may_take(object), "{object:?} goes with the new {root:?}");
            }
        }

        /// Rule 2, for the relations that Zeabur reads from owner references: an earlier owner
        /// ties nothing to the object that has its name now.
        #[test]
        fn an_earlier_owner_ties_nothing_to_its_name(project in project()) {
            let read = project.read();
            let find = |kind: &str, name: &str| {
                let mut objects = project.objects.iter();
                objects.find(|o| o.id.kind.wire() == kind && o.id.name == name)
            };
            for relation in evidence(&read.snapshot).relations() {
                if relation.origin.field_path.as_deref() != Some("metadata.ownerReferences") {
                    continue;
                }
                let owned = find(&relation.origin.kind, &relation.origin.name).unwrap();
                let is_earlier = |o: &Id| find(&o.kind.wire(), &o.name).is_some_and(|n| n.id != *o);
                prop_assert!(!owned.owners.iter().all(is_earlier), "{relation:?}");
                if let Some(object) = find(&relation.object.kind, &relation.object.name) {
                    let is_tied = object.id == owned.id || is_owned(&project, owned, &object.id);
                    prop_assert!(is_tied, "{relation:?}");
                }
            }
        }
    }

    /// Nothing says who made the Secret `<route>-tls` of an Ingress.
    fn has_own_certificate(objects: &[Object]) -> bool {
        let mut routes = objects.iter().filter(|o| o.id.kind == Ingress);
        routes.any(|route| {
            let name = (Secret, format!("{}-tls", route.id.name));
            let mut secrets = objects.iter().filter(|o| o.id.has_name(&name));
            secrets.any(|o| o.owners.is_empty() && o.label.is_none())
        })
    }

    /// The kinds of name collision, each with whether `project` has it.
    fn collisions(project: &Project) -> [(&'static str, bool); 10] {
        let objects = &project.objects;
        let is_root = |o: &&Object| o.id.kind.is_workload() || o.id.kind.is_database();
        let of_name = |name: &str| {
            let named = objects.iter().filter(is_root).filter(|o| o.id.name == name);
            named.count()
        };
        let databases = |name: &&str| {
            let named = objects.iter().filter(|o| o.id.name == **name);
            named.filter(|o| o.id.kind.is_database()).count()
        };
        let owners = || objects.iter().flat_map(|o| &o.owners);
        let has_name = |id: &Id| {
            objects
                .iter()
                .any(|o| o.id.has_name(&(id.kind, id.name.clone())))
        };
        let is_gone = |id: &&Id| project.get(id).is_none();
        let users = |object: &Object| {
            let name = (object.id.kind, object.id.name.clone());
            objects.iter().filter(|o| o.names.contains(&name)).count()
        };
        let is_read = |o: &&Object| matches!(o.id.kind, Secret | ConfigMap | PersistentVolumeClaim);
        let selected = |service: &Name| {
            let service = objects.iter().find(|o| o.id.has_name(service));
            let selects = |o: &&Object| {
                service.is_some_and(|service| service.names.contains(&(Pod, o.app.clone())))
            };
            let workloads = objects.iter().filter(|o| o.id.kind.is_workload());
            workloads.filter(selects).count()
        };
        let is_route = |o: &&Object| matches!(o.id.kind, Ingress | HTTPRoute);
        let of_other_set = |claim: &Object| {
            claim.id.kind == PersistentVolumeClaim
                && objects.iter().any(|set| {
                    let prefix = format!("storage-{}-", set.id.name);
                    let rest = claim.id.name.strip_prefix(&prefix);
                    set.id.kind == StatefulSet && rest.is_some_and(|rest| rest.contains('-'))
                })
        };
        [
            (
                "two kinds have one name",
                NAMES.iter().any(|n| of_name(n) > 1),
            ),
            (
                "three databases have one name",
                NAMES.iter().any(|n| databases(n) > 2),
            ),
            (
                "an owner was made again under its name",
                owners().filter(is_gone).any(has_name),
            ),
            (
                "an owner is gone",
                owners().filter(is_gone).any(|id| !has_name(id)),
            ),
            (
                "a claim is named like one of another StatefulSet",
                objects.iter().any(of_other_set),
            ),
            (
                "the label names the deleted object, and no owner does",
                objects
                    .iter()
                    .any(|o| o.owners.is_empty() && is_labelled_for(o, &project.deleted)),
            ),
            (
                "only the name is that of the deleted object",
                objects.iter().any(|o| {
                    o.id != project.deleted
                        && o.owners.is_empty()
                        && o.label.is_none()
                        && o.id.name == project.deleted.name
                }),
            ),
            (
                "two objects name one Secret, ConfigMap or claim",
                objects.iter().filter(is_read).any(|o| users(o) > 1),
            ),
            (
                "a certificate has the name cert-manager would give it",
                has_own_certificate(objects),
            ),
            (
                "a route leads to two services",
                objects
                    .iter()
                    .filter(is_route)
                    .any(|o| o.names.iter().map(selected).sum::<usize>() > 1),
            ),
        ]
    }

    /// The rules only say something about projects in which names collide. The projects are always
    /// the same: the shares of a few projects differ from one seed to the next.
    #[test]
    fn names_collide_often() {
        const PROJECTS: u32 = 1000;
        let mut runner = TestRunner::new(ProptestConfig {
            rng_seed: RngSeed::Fixed(2540),
            ..config()
        });
        let mut found: BTreeMap<&str, u32> = BTreeMap::new();
        for _ in 0..PROJECTS {
            let project = project().new_tree(&mut runner).unwrap().current();
            let along = taken(&project).is_some_and(|taken| taken.len() > 1);
            let takes = ("the deletion takes something along", along);
            for (collision, has) in collisions(&project).into_iter().chain([takes]) {
                *found.entry(collision).or_default() += u32::from(has);
            }
        }
        for (collision, times) in found {
            let percent = times * 100 / PROJECTS;
            println!("{percent:3} % {collision}");
            assert!(percent >= 5, "{collision}: only {percent} %");
        }
    }
}
