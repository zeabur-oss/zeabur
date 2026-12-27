//! Variations on the inputs and parameters of mutation fixtures.
#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

mod ops;

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use zeabur_plan::{Plan, Warning, Write};
    use zeabur_test_support::fixtures::Fixture;
    use zeabur_test_support::load;

    use super::ops;

    fn case(name: &str) -> Fixture {
        let mut cases = load!("mutation").unwrap();
        cases.retain(|fixture| fixture.name == format!("mutation/{name}"));
        cases.pop().unwrap()
    }

    fn with_params(mut fixture: Fixture, params: Value) -> Result<Value, String> {
        fixture.case.params = params;
        ops::run(&fixture)
    }

    #[test]
    fn a_public_name_and_selector_do_not_make_a_port_ours() {
        for (labels, opens) in [
            (Value::Null, false),
            (json!({"app.kubernetes.io/name": "web"}), false),
            (json!({"zeabur.com/service": "other"}), true),
        ] {
            let mut fixture = case("plan-public-port-close-deletes-the-service");
            let public = fixture
                .input
                .iter_mut()
                .find(|o| o["spec"]["type"] == "LoadBalancer")
                .unwrap();
            public["metadata"]["labels"] = labels;
            let service = serde_json::from_value(public.clone()).unwrap();
            assert_eq!(zeabur_graph::endpoint(&service).opens.is_some(), opens);
            assert_eq!(ops::run(&fixture).unwrap()["error"], "not_public");
            fixture.case.params["request"]["changes"][0]["remove"] = json!(false);
            assert_eq!(ops::run(&fixture).unwrap()["error"], "already_public");
        }
    }

    fn deletes_issued(fixture: &Fixture) -> bool {
        let plan: Plan = serde_json::from_value(ops::run(fixture).unwrap()).unwrap();
        assert!(
            plan.warnings
                .iter()
                .any(|w| matches!(w, Warning::OwnCertificate { .. }))
        );
        plan.objects.iter().any(|o| {
            o.target.kind == "Certificate"
                && o.target.name == "shop-tls"
                && matches!(o.write, Write::Delete { .. })
        })
    }

    #[test]
    fn moving_one_domain_keeps_the_certificate_of_the_other_domain() {
        let mut fixture = case("plan-certificate-own-on-a-shared-issuing-ingress-moves-the-domain");
        let issued = case("plan-certificate-own-replaces-the-issued-one");
        fixture.input.extend(issued.objects("Certificate").cloned());
        assert!(deletes_issued(&fixture));
        for tls in [
            json!([{"hosts": ["shop.example.test", "www.example.test"], "secretName": "shop-tls"}]),
            json!([{"hosts": ["shop.example.test"], "secretName": "shop-tls"},
                   {"hosts": ["www.example.test"], "secretName": "shop-tls"}]),
        ] {
            let route = fixture
                .input
                .iter_mut()
                .find(|o| o["kind"] == "Ingress")
                .unwrap();
            route["spec"]["tls"] = tls;
            assert!(!deletes_issued(&fixture));
        }
    }

    #[test]
    fn replacing_a_certificate_keeps_it_while_another_ingress_uses_it() {
        let mut fixture = case("plan-certificate-own-replaces-the-issued-one");
        let mut other = fixture.objects("Ingress").next().unwrap().clone();
        other["metadata"]["name"] = json!("other");
        other["metadata"]["uid"] = json!("other-uid");
        other["spec"]["rules"][0]["host"] = json!("www.example.test");
        other["spec"]["tls"][0]["hosts"] = json!(["www.example.test"]);
        fixture.input.push(other);
        assert!(!deletes_issued(&fixture));
        fixture.case.params["request"]["changes"].as_array_mut().unwrap().insert(0, json!({
            "op": "removeDomain", "route": {"kind": "Ingress", "name": "other"}, "hostname": "www.example.test"
        }));
        assert!(deletes_issued(&fixture));
    }

    #[test]
    fn a_misspelt_extra_or_mistyped_parameter_fails_the_load() {
        let plan = case("plan-env-set-new-variable");
        assert!(ops::run(&plan).is_ok());
        let request = plan.case.params["request"].clone();
        let mut nested = request.clone();
        nested["changes"][0]["changes"][0]["valu"] = json!("production");
        for params in [
            json!({"requst": request}),
            json!({"request": request, "reloadr": true}),
            json!({"request": request, "reloader": "yes"}),
            json!({"request": nested}),
        ] {
            let error = with_params(plan.clone(), params.clone()).unwrap_err();
            assert!(
                error.contains("params of mutation.plan"),
                "{params}: {error}"
            );
        }
    }
}
