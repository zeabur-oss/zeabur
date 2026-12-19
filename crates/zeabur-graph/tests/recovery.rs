//! The service recovery corpus (`fixtures/recovery`): its labels hold together, and the benchmark
//! catches what placement coverage cannot.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the corpus holds Kubernetes objects of any kind"
)]

mod benchmark;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::benchmark::{Case, Method, Object, Part, load, report, score};

    fn corpus() -> Vec<Case> {
        load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/recovery")).unwrap()
    }

    /// Each object has one answer, and every membership rests on an edge.
    #[test]
    fn every_label_names_objects_of_its_case_and_agrees_with_the_edges() {
        let mut problems = Vec::new();
        for case in corpus() {
            let expected = &case.expected;
            let objects = case.objects().unwrap();
            let workloads: BTreeSet<String> = objects
                .iter()
                .filter(|o| o.is_workload())
                .map(Object::reference)
                .collect();
            let others: Vec<String> = objects
                .iter()
                .filter(|o| !o.is_workload())
                .map(Object::reference)
                .collect();
            let mut problem = |text: String| problems.push(format!("{}: {text}", case.id));
            let services: BTreeSet<String> = expected.services.keys().cloned().collect();
            if services != workloads {
                problem(format!("services {services:?}, workloads {workloads:?}"));
            }
            let mut labelled: Vec<&String> = expected
                .services
                .values()
                .flatten()
                .chain(expected.shared.keys())
                .chain(&expected.orphans)
                .chain(&expected.unknown)
                .collect();
            labelled.sort();
            let mut all: Vec<&String> = others.iter().collect();
            all.sort();
            if labelled != all {
                problem(format!("labelled {labelled:?}, objects {all:?}"));
            }
            let joined = |workload: &String, object: &String| {
                expected
                    .edges
                    .iter()
                    .any(|e| &e.workload == workload && &e.object == object)
            };
            for (object, owners) in expected.owners() {
                if expected.shared.contains_key(&object) && owners.len() < 2 {
                    problem(format!("{object} is shared by fewer than two workloads"));
                }
                for workload in &owners {
                    if !joined(workload, &object) {
                        problem(format!("{object} is under {workload} with no edge"));
                    }
                }
                let stray = expected
                    .edges
                    .iter()
                    .filter(|e| e.object == object && !owners.contains(&e.workload));
                for edge in stray {
                    problem(format!("{object} has an edge from {}", edge.workload));
                }
            }
            for edge in &expected.edges {
                if !workloads.contains(&edge.workload) {
                    problem(format!("edge from {}, not a workload", edge.workload));
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The mislabelled ConfigMap is placed under a service, which is all placement coverage asks,
    /// but under the wrong one, and the benchmark names it with its case.
    #[test]
    fn a_wrong_association_passes_placement_and_fails_the_benchmark() {
        let corpus = corpus();
        let case = corpus
            .iter()
            .find(|c| c.id == "label-names-wrong-workload")
            .unwrap();
        let prediction = Method::LabelsOnly.predict(case).unwrap();
        assert!(prediction.owners.contains_key("ConfigMap/web-config"));
        let scored = score(case, &prediction);
        assert_eq!(scored.placed.right, scored.placed.total);
        assert!(scored.correct.right < scored.correct.total);
        assert!(
            scored.mismatches.iter().any(|m| m.part == Part::Owners
                && m.case == "label-names-wrong-workload"
                && m.text.starts_with("ConfigMap/web-config:")),
            "{:?}",
            scored.mismatches
        );
    }

    #[test]
    fn an_edge_to_an_unknown_object_is_not_scored() {
        let corpus = corpus();
        let case = corpus
            .iter()
            .find(|c| c.id == "partial-visibility")
            .unwrap();
        let mut prediction = Method::Graph.predict(case).unwrap();
        let before = score(case, &prediction);
        prediction.edges.insert(
            "Deployment/api env ConfigMap/generated-routes"
                .to_owned()
                .try_into()
                .unwrap(),
        );
        let after = score(case, &prediction);
        assert_eq!(after.pairs, before.pairs);
        assert_eq!(after.edges, before.edges);
        assert_eq!(after.mismatches.len(), before.mismatches.len());
    }

    /// Dropping the shared objects of `overlapping-selectors` leaves no service group exact.
    #[test]
    fn a_group_without_its_shared_members_is_not_exact() {
        let corpus = corpus();
        let case = corpus
            .iter()
            .find(|c| c.id == "overlapping-selectors")
            .unwrap();
        let mut prediction = Method::Graph.predict(case).unwrap();
        for object in case.expected.shared.keys() {
            prediction.owners.remove(object);
        }
        let scored = score(case, &prediction);
        assert_eq!(scored.groups.right, 0, "{:?}", scored.groups);
    }

    #[test]
    fn every_method_answers_every_case() {
        let text = report(&corpus()).unwrap();
        for method in Method::ALL {
            assert!(text.contains(method.name()), "{text}");
        }
    }
}
