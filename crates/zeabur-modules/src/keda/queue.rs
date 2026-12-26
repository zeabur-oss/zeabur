//! How much work waits in the queues that a `ScaledObject` scales on.
//!
//! KEDA gives each trigger's metric to the `HorizontalPodAutoscaler` it writes. The autoscaler's
//! status has the last value that it read [hpa]. A scaler reads its queue for scaling, so its
//! metric is the waiting work only in some settings. [`Queue::of`] knows them for KEDA v2.21.0
//! [scalers].
//!
//! [hpa]: https://github.com/kubernetes/kubernetes/blob/v1.37.4/pkg/controller/podautoscaler/horizontal.go
//! [scalers]: https://github.com/kedacore/keda/tree/v2.21.0/pkg/scalers

use k8s_openapi::api::autoscaling::v2::{HorizontalPodAutoscaler, MetricValueStatus};
use zeabur_model::kernel::quantity::millicores;

use super::crd::{ScaleTrigger, ScaledObject};

/// What the metric of a trigger on a queue says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Queue {
    /// The work that waits.
    Waiting,
    /// Another number, such as the longest of several queues.
    Other,
}

impl Queue {
    /// `None` when the trigger does not count what waits in a queue.
    fn of(trigger: &ScaleTrigger) -> Option<Self> {
        let set = |key: &str| {
            trigger
                .metadata
                .get(key)
                .map(String::as_str)
                .filter(|v| !v.is_empty())
        };
        let on = |key: &str| matches!(set(key), Some("true" | "True" | "TRUE" | "t" | "T" | "1"));
        let sums = matches!(set("operation"), None | Some("sum"));
        let waiting = match trigger.type_.as_str() {
            // The other modes are rates.
            "rabbitmq" if !matches!(set("mode"), None | Some("QueueLength")) => return None,
            "rabbitmq" => !on("useRegex") || sums,
            "gcp-pubsub"
                if !matches!(
                    set("mode"),
                    None | Some("SubscriptionSize" | "NumUndeliveredMessages")
                ) =>
            {
                return None;
            }
            "azure-servicebus" => sums,
            // The default is the longest queue.
            "ibmmq" => {
                let queues = set("queueName").or_else(|| set("queueNames"));
                set("operation") == Some("sum") || queues.is_some_and(|q| !q.contains(','))
            }
            // At most `lagThreshold` for each partition, so that no replica is without one.
            "kafka" | "apache-kafka" => {
                on("allowIdleConsumers")
                    && !on("limitToPartitionsWithLag")
                    && !on("ensureEvenDistributionOfPartitions")
            }
            "liiklus" => false,
            // Its other targets are a size in megabytes and a rate.
            "solace-event-queue" if set("messageCountTarget").is_none() => return None,
            "activemq"
            | "artemis-queue"
            | "aws-sqs-queue"
            | "azure-queue"
            | "beanstalkd"
            | "gcp-cloudtasks"
            | "gcp-pubsub"
            | "nats-jetstream"
            | "nsq"
            | "pulsar"
            | "redis"
            | "redis-cluster"
            | "redis-sentinel"
            | "redis-streams"
            | "redis-cluster-streams"
            | "redis-sentinel-streams"
            | "solace-event-queue" => true,
            _ => return None,
        };
        Some(if waiting { Self::Waiting } else { Self::Other })
    }
}

/// Whether `object` scales on how much work waits in a queue.
#[must_use]
pub(super) fn scales_on_queue(object: &ScaledObject) -> bool {
    object.spec.triggers.iter().any(|t| Queue::of(t).is_some())
}

/// The work that waits in the queues of `object`, as `autoscaler` read it last; `None` when it is
/// not known. `wanted` and `running` are `spec.replicas` and `status.replicas` of the workload.
///
/// The autoscaler divided by the replicas that ran when it read the queue, up to 15 seconds ago. So
/// an average is only used while the replicas do not change.
#[must_use]
pub fn waiting(
    object: &ScaledObject,
    autoscaler: &HorizontalPodAutoscaler,
    wanted: i32,
    running: i32,
) -> Option<u64> {
    let divided_by = autoscaler.status.as_ref().and_then(|s| s.current_replicas);
    let replicas = divided_by.filter(|&n| n == wanted && n == running);
    if !reads(autoscaler) || object.has_formula() || object.holds("Fallback") {
        return None;
    }
    let queues = object
        .spec
        .triggers
        .iter()
        .enumerate()
        .filter_map(|(index, trigger)| Some((index, trigger, Queue::of(trigger)?)));
    let mut total = None;
    for (index, trigger, queue) in queues {
        if queue == Queue::Other {
            return None;
        }
        // KEDA gives trigger `n` the metric `s<n>-…`. Solace has one for each of its targets.
        let prefix = format!("s{index}-");
        let suffix = if trigger.type_ == "solace-event-queue" {
            "-msgcount"
        } else {
            ""
        };
        let value = current(autoscaler, |name| {
            name.starts_with(&prefix) && name.ends_with(suffix)
        })?;
        total = Some(whole(value, replicas)?.checked_add(total.unwrap_or(0))?);
    }
    total
}

/// Whether the autoscaler's metrics are of now. It keeps the old ones when it cannot read the
/// scale of its target, and then only `AbleToScale` says so.
fn reads(autoscaler: &HorizontalPodAutoscaler) -> bool {
    let is = |type_: &str, status: &str| {
        autoscaler
            .status
            .iter()
            .flat_map(|s| s.conditions.iter().flatten())
            .any(|c| c.type_ == type_ && c.status == status)
    };
    is("ScalingActive", "True") && !is("AbleToScale", "False")
}

/// The current value of the external metric whose name `is_one` accepts. A metric that could not be
/// read has an entry without a name.
fn current(
    autoscaler: &HorizontalPodAutoscaler,
    is_one: impl Fn(&str) -> bool,
) -> Option<&MetricValueStatus> {
    autoscaler
        .status
        .as_ref()?
        .current_metrics
        .iter()
        .flatten()
        .filter_map(|metric| metric.external.as_ref())
        .find(|external| is_one(&external.metric.name))
        .map(|external| &external.current)
}

/// The total behind `value`. For an average target the autoscaler divides the total by the
/// target's `status.replicas` and rounds it up to a thousandth [average].
///
/// [average]: https://github.com/kubernetes/kubernetes/blob/v1.37.4/pkg/controller/podautoscaler/replica_calculator.go
fn whole(value: &MetricValueStatus, replicas: Option<i32>) -> Option<u64> {
    let thousandths = match (&value.average_value, &value.value) {
        (Some(average), _) => {
            let replicas = u64::try_from(replicas?).ok().filter(|&n| n > 0)?;
            below_limit(&average.0)?.checked_mul(replicas)?
        }
        (None, Some(total)) => below_limit(&total.0)?,
        (None, None) => return None,
    };
    Some(thousandths.saturating_add(500) / 1000)
}

/// `quantity` in thousandths; `None` at the most an `int64` holds, where the autoscaler stops.
fn below_limit(quantity: &str) -> Option<u64> {
    millicores(quantity).filter(|&n| i64::try_from(n).is_ok_and(|n| n < i64::MAX))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn scaled(triggers: &Value) -> ScaledObject {
        serde_json::from_value(json!({
            "apiVersion": "keda.sh/v1alpha1", "kind": "ScaledObject", "metadata": {"name": "web"},
            "spec": {"scaleTargetRef": {"name": "web"}, "triggers": triggers}
        }))
        .unwrap()
    }

    fn one(type_: &str, metadata: &Value) -> ScaledObject {
        scaled(&json!([{"type": type_, "metadata": metadata}]))
    }

    fn orders() -> ScaledObject {
        one(
            "rabbitmq",
            &json!({"queueName": "orders", "mode": "QueueLength", "value": "5"}),
        )
    }

    fn metric(name: &str, current: &Value) -> Value {
        json!({"type": "External", "external": {"metric": {"name": name}, "current": current}})
    }

    fn average(name: &str, value: &str) -> Value {
        metric(name, &json!({"averageValue": value}))
    }

    /// The work that waits while the autoscaler saw as many `replicas` as there are.
    fn waiting(
        object: &ScaledObject,
        autoscaler: &HorizontalPodAutoscaler,
        replicas: i32,
    ) -> Option<u64> {
        let mut autoscaler = autoscaler.clone();
        if let Some(status) = autoscaler.status.as_mut() {
            status.current_replicas = Some(replicas);
        }
        super::waiting(object, &autoscaler, replicas, replicas)
    }

    fn autoscaler(conditions: &[(&str, &str)], metrics: &[Value]) -> HorizontalPodAutoscaler {
        let conditions: Vec<Value> = conditions
            .iter()
            .map(|(type_, status)| json!({"type": type_, "status": status}))
            .collect();
        serde_json::from_value(json!({
            "metadata": {"name": "keda-hpa-web"},
            "status": {"desiredReplicas": 1, "conditions": conditions, "currentMetrics": metrics}
        }))
        .unwrap()
    }

    const READS: [(&str, &str); 2] = [("AbleToScale", "True"), ("ScalingActive", "True")];

    #[test]
    fn an_average_is_of_the_replicas_and_a_value_is_the_total() {
        let of = |current: Value, replicas| {
            let read = autoscaler(&READS, &[metric("s0-rabbitmq-orders", &current)]);
            waiting(&orders(), &read, replicas)
        };
        assert_eq!(of(json!({"averageValue": "35500m"}), 2), Some(71));
        // 100 over 3, rounded up at a thousandth.
        assert_eq!(of(json!({"averageValue": "33334m"}), 3), Some(100));
        assert_eq!(of(json!({"averageValue": "2k"}), 4), Some(8000));
        assert_eq!(of(json!({"averageValue": "0"}), 1), Some(0));
        assert_eq!(of(json!({"value": "71"}), 2), Some(71));
    }

    #[test]
    fn an_average_is_not_used_while_the_replicas_change() {
        let of = |current: Value, (seen, wanted, running)| {
            let mut read = autoscaler(&READS, &[metric("s0-rabbitmq-orders", &current)]);
            read.status.as_mut().unwrap().current_replicas = seen;
            super::waiting(&orders(), &read, wanted, running)
        };
        for (replicas, expected) in [
            ((Some(4), 4, 4), Some(148)),
            // It read the queue before the three new ones ran.
            ((Some(1), 4, 4), None),
            ((Some(4), 4, 5), None),
            ((Some(4), 2, 4), None),
            ((None, 1, 1), None),
        ] {
            let average = json!({"averageValue": "37"});
            assert_eq!(of(average, replicas), expected, "{replicas:?}");
            assert_eq!(of(json!({"value": "37"}), replicas), Some(37));
        }
    }

    #[test]
    fn a_value_that_says_nothing_is_not_known() {
        let of = |metrics: &[Value], replicas| {
            waiting(&orders(), &autoscaler(&READS, metrics), replicas)
        };
        let full = i64::MAX;
        for (metrics, replicas) in [
            (vec![], 2),
            (vec![average("", "0")], 2),
            (vec![json!({"type": "External"})], 2),
            (vec![metric("s0-rabbitmq-orders", &json!({}))], 2),
            (vec![average("s0-rabbitmq-orders", "5")], 0),
            (vec![average("s0-rabbitmq-orders", &format!("{full}m"))], 1),
            (vec![average("s0-rabbitmq-orders", &format!("-{full}m"))], 1),
        ] {
            assert_eq!(of(&metrics, replicas), None, "{metrics:?}");
        }
    }

    #[test]
    fn an_autoscaler_that_does_not_read_keeps_an_old_value() {
        for (conditions, expected) in [
            (
                vec![("AbleToScale", "True"), ("ScalingActive", "True")],
                Some(10),
            ),
            (vec![("ScalingActive", "True")], Some(10)),
            (
                vec![("AbleToScale", "False"), ("ScalingActive", "True")],
                None,
            ),
            (
                vec![("AbleToScale", "True"), ("ScalingActive", "False")],
                None,
            ),
            (
                vec![("AbleToScale", "True"), ("ScalingActive", "Unknown")],
                None,
            ),
            (vec![], None),
        ] {
            let read = autoscaler(&conditions, &[average("s0-rabbitmq-orders", "5")]);
            assert_eq!(waiting(&orders(), &read, 2), expected, "{conditions:?}");
        }
    }

    #[test]
    fn each_queue_has_the_metric_of_its_place_and_they_add_up() {
        let trigger = |type_: &str, metadata: Value| json!({"type": type_, "metadata": metadata});
        let cron = trigger("cron", json!({}));
        let sqs = trigger("aws-sqs-queue", json!({"queueURL": "q"}));
        let redis = trigger("redis", json!({"listName": "jobs"}));
        let object = scaled(&json!([cron, sqs, redis]));
        let metrics = [
            average("s0-cron", "100"),
            average("s1-aws-sqs-q", "3"),
            average("s2-redis-jobs", "4"),
        ];
        assert_eq!(waiting(&object, &autoscaler(&READS, &metrics), 1), Some(7));
        // The number of one queue is not the number of both.
        let one_read = [average("s0-cron", "100"), average("s1-aws-sqs-q", "3")];
        assert_eq!(waiting(&object, &autoscaler(&READS, &one_read), 1), None);
        // `s1-` is not the start of `s10-`.
        let tenth = [average("s10-aws-sqs-q", "3"), average("s2-redis-jobs", "4")];
        assert_eq!(waiting(&object, &autoscaler(&READS, &tenth), 1), None);
    }

    #[test]
    fn a_formula_or_a_fallback_stands_in_for_the_queue() {
        let read = autoscaler(&READS, &[average("s0-rabbitmq-orders", "5")]);
        let mut formula = orders();
        formula.spec.advanced = serde_json::from_value(
            json!({"scalingModifiers": {"formula": "orders * 2", "target": "5"}}),
        )
        .unwrap();
        let mut fallback = orders();
        fallback.status =
            serde_json::from_value(json!({"conditions": [{"type": "Fallback", "status": "True"}]}))
                .unwrap();
        assert_eq!(waiting(&orders(), &read, 1), Some(5));
        for object in [formula, fallback] {
            assert!(scales_on_queue(&object));
            assert_eq!(waiting(&object, &read, 1), None);
        }
    }

    #[test]
    fn only_settings_that_count_waiting_work_have_a_number() {
        let read = autoscaler(&READS, &[average("s0-any", "5")]);
        for (type_, metadata, expected) in [
            ("cron", json!({}), (false, None)),
            (
                "prometheus",
                json!({"query": "queue_length"}),
                (false, None),
            ),
            ("nats-jetstream", json!({}), (true, Some(5))),
            ("rabbitmq", json!({"queueLength": "5"}), (true, Some(5))),
            ("rabbitmq", json!({"mode": "MessageRate"}), (false, None)),
            ("rabbitmq", json!({"useRegex": "true"}), (true, Some(5))),
            (
                "rabbitmq",
                json!({"useRegex": "true", "operation": "max"}),
                (true, None),
            ),
            ("gcp-pubsub", json!({}), (true, Some(5))),
            (
                "gcp-pubsub",
                json!({"mode": "OldestUnackedMessageAge"}),
                (false, None),
            ),
            ("azure-servicebus", json!({}), (true, Some(5))),
            (
                "azure-servicebus",
                json!({"operation": "avg"}),
                (true, None),
            ),
            ("ibmmq", json!({"queueName": "a"}), (true, Some(5))),
            ("ibmmq", json!({"queueNames": "a,b"}), (true, None)),
            (
                "ibmmq",
                json!({"queueNames": "a,b", "operation": "sum"}),
                (true, Some(5)),
            ),
            ("kafka", json!({"topic": "t"}), (true, None)),
            (
                "kafka",
                json!({"topic": "t", "allowIdleConsumers": "true"}),
                (true, Some(5)),
            ),
            (
                "kafka",
                json!({"topic": "t", "allowIdleConsumers": "true",
                    "ensureEvenDistributionOfPartitions": "true"}),
                (true, None),
            ),
            ("liiklus", json!({}), (true, None)),
            (
                "solace-event-queue",
                json!({"messageReceiveRateTarget": "5"}),
                (false, None),
            ),
        ] {
            let object = one(type_, &metadata);
            assert_eq!(
                (scales_on_queue(&object), waiting(&object, &read, 1)),
                expected,
                "{type_} {metadata}"
            );
        }
    }

    #[test]
    fn of_the_metrics_of_solace_only_the_messages_count() {
        let object = one(
            "solace-event-queue",
            &json!({"messageCountTarget": "5", "messageSpoolUsageTarget": "5"}),
        );
        let metrics = [
            average("s0-solace-q-msgspoolusage", "9000"),
            average("s0-solace-q-msgcount", "5"),
        ];
        assert_eq!(waiting(&object, &autoscaler(&READS, &metrics), 1), Some(5));
    }
}
