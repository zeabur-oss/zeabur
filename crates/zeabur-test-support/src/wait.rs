//! Waiting for a cluster, which answers when it is ready and not before.

use std::fmt::Display;
use std::time::Duration;

const POLL: Duration = Duration::from_millis(250);

/// Asks `probe` again and again until it answers `Ok`, and returns that. An `Err` holds what the
/// cluster said instead.
///
/// # Panics
///
/// After `limit`, also when it is `probe` that does not return, with what was awaited and what was
/// last seen.
#[expect(
    clippy::panic,
    reason = "a test cannot go on without what it waits for"
)]
pub async fn until<T, E: Display>(
    what: &str,
    limit: Duration,
    mut probe: impl AsyncFnMut() -> Result<T, E>,
) -> T {
    let mut last = "no answer".to_owned();
    let polling = async {
        loop {
            match probe().await {
                Ok(value) => return value,
                Err(seen) => last = seen.to_string(),
            }
            tokio::time::sleep(POLL).await;
        }
    };
    tokio::time::timeout(limit, polling)
        .await
        .unwrap_or_else(|_| panic!("waited {limit:?} for {what}; last saw: {last}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHORT: Duration = Duration::from_millis(20);

    #[tokio::test]
    async fn it_asks_until_the_answer_is_there() {
        let mut asked = 0;
        let answer = until("a third answer", Duration::from_secs(60), async || {
            asked += 1;
            if asked == 3 {
                Ok("ready")
            } else {
                Err("not yet")
            }
        })
        .await;
        assert_eq!(answer, "ready");
    }

    #[tokio::test]
    #[should_panic(expected = "waited 20ms for the pod to run; last saw: Pending")]
    async fn a_wait_that_runs_out_says_what_was_last_seen() {
        until("the pod to run", SHORT, async || Err::<(), _>("Pending")).await;
    }

    #[tokio::test]
    #[should_panic(expected = "waited 20ms for the pod to run; last saw: no answer")]
    async fn a_question_without_an_answer_ends_too() {
        until("the pod to run", SHORT, async || {
            std::future::pending::<Result<(), String>>().await
        })
        .await;
    }
}
