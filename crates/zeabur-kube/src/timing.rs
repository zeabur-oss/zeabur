//! How much of a piece of work waited on kube-apiserver.
//!
//! It counts the requests the work sent and the time at least one of them was open. With
//! requests sent together, that time is close to the slowest
//! of them; with requests sent one after another, it is their sum. So the open time divided by
//! one round trip is about the number of round trips the work waited for in turn.
//!
//! Only requests sent from the task that runs [`measured`] are counted: a spawned task has its
//! own. A request is open until it receives response headers, fails, or is cancelled.

use std::cell::RefCell;
use std::future::Future;
use std::time::{Duration, Instant};

tokio::task_local! {
    static OPEN: RefCell<Vec<(Instant, Instant)>>;
}

/// The requests a piece of work sent to kube-apiserver.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Calls {
    /// The requests sent.
    pub count: usize,
    /// The time at least one request was open.
    pub open: Duration,
}

/// Runs `work`, and gives what it sent to kube-apiserver with its output.
pub async fn measured<F: Future>(work: F) -> (F::Output, Calls) {
    let (output, spans) = OPEN
        .scope(RefCell::new(Vec::new()), async {
            let output = work.await;
            (output, OPEN.with(RefCell::take))
        })
        .await;
    (output, calls(spans))
}

pub(crate) struct Request(pub(crate) Instant);

impl Drop for Request {
    fn drop(&mut self) {
        record(self.0);
    }
}

/// Notes one request, open from `start` until now, for the work [`measured`] runs, if any.
fn record(start: Instant) {
    let end = Instant::now();
    // Outside `measured`, there is nothing to note it in.
    if OPEN
        .try_with(|open| open.borrow_mut().push((start, end)))
        .is_err()
    {}
}

fn calls(mut spans: Vec<(Instant, Instant)>) -> Calls {
    spans.sort_unstable();
    let mut open = Duration::ZERO;
    let mut current: Option<(Instant, Instant)> = None;
    for (start, end) in spans.iter().copied() {
        current = match current {
            Some((from, to)) if start <= to => Some((from, to.max(end))),
            Some((from, to)) => {
                open += to - from;
                Some((start, end))
            }
            None => Some((start, end)),
        };
    }
    if let Some((from, to)) = current {
        open += to - from;
    }
    Calls {
        count: spans.len(),
        open,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_sent_together_count_once_and_in_turn_add_up() {
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        let together = calls(vec![(at(0), at(150)), (at(10), at(160)), (at(20), at(140))]);
        assert_eq!(together.count, 3);
        assert_eq!(together.open, Duration::from_millis(160));
        let in_turn = calls(vec![
            (at(0), at(150)),
            (at(150), at(300)),
            (at(400), at(550)),
        ]);
        assert_eq!(in_turn.open, Duration::from_millis(450));
    }

    #[tokio::test]
    async fn only_the_requests_of_the_measured_work_count() {
        record(Instant::now());
        let ((), calls) = measured(async { record(Instant::now()) }).await;
        assert_eq!(calls.count, 1);
    }
}
