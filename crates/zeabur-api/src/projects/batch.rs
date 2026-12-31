//! Batch simultaneous overview requests before the first LIST. Never share an in-flight
//! or completed snapshot with a later request, even on the same connection.
//!
//! The reads take turns, because what a project's objects take in memory adds up with every person
//! who opens a page. A read in its turn waits for turns of the client to kube-apiserver, and
//! nothing that holds one of those waits for a turn here, so the two cannot block each other.

use std::sync::{Arc, Weak};
use std::time::Duration;

use tokio::sync::{Mutex, OnceCell, Semaphore};

use super::{ApiError, Cluster, ProjectRead, Timestamp, read};

/// How many projects the server reads at the same time, for everybody.
const TURNS: usize = 8;

/// How long a read has its turn. One that takes longer waits for kube-apiserver, and goes on
/// without: the reads behind it start, and it still answers or fails as it would alone.
const TURN: Duration = Duration::from_secs(5);

/// Requests about to read a project together, scoped to one API instance.
#[derive(Debug)]
pub struct Reads {
    turns: Semaphore,
    // Only callers own a batch. Cancelling every request drops the connection and the read.
    waiting: Mutex<Vec<Weak<Batch>>>,
}

impl Default for Reads {
    fn default() -> Self {
        Self {
            turns: Semaphore::new(TURNS),
            waiting: Mutex::default(),
        }
    }
}

struct Batch {
    connection: Arc<dyn Cluster>,
    project: String,
    result: OnceCell<Result<Arc<ProjectRead>, ApiError>>,
}

impl Reads {
    /// The answer of `read`, which reads one project, when it is its turn.
    pub(crate) async fn in_turn<T>(&self, read: impl Future<Output = T>) -> T {
        let turn = self.turns.acquire().await;
        let mut read = std::pin::pin!(read);
        if let Ok(answer) = tokio::time::timeout(TURN, &mut read).await {
            return answer;
        }
        drop(turn);
        read.await
    }

    async fn join(&self, connection: &Arc<dyn Cluster>, project: &str) -> Arc<Batch> {
        let mut waiting = self.waiting.lock().await;
        waiting.retain(|entry| entry.strong_count() > 0);
        if let Some(batch) = waiting
            .iter()
            .filter_map(Weak::upgrade)
            .find(|batch| Arc::ptr_eq(&batch.connection, connection) && batch.project == project)
        {
            return batch;
        }
        let batch = Arc::new(Batch {
            connection: Arc::clone(connection),
            project: project.to_owned(),
            result: OnceCell::new(),
        });
        waiting.push(Arc::downgrade(&batch));
        batch
    }

    pub(crate) async fn get(
        &self,
        connection: &Arc<dyn Cluster>,
        project: &str,
        clock: fn() -> Timestamp,
    ) -> Result<Arc<ProjectRead>, ApiError> {
        let batch = self.join(connection, project).await;
        batch
            .result
            .get_or_init(|| async {
                // Allow requests from the same browser turn to arrive over separate connections.
                tokio::time::sleep(Duration::from_millis(3)).await;
                self.waiting
                    .lock()
                    .await
                    .retain(|entry| !entry.ptr_eq(&Arc::downgrade(&batch)));
                self.in_turn(async { read(connection.as_ref(), project, clock()).await })
                    .await
                    .map(Arc::new)
            })
            .await
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
    use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
    use zeabur_kube::memory::{MemoryCluster, State};

    use super::*;

    fn connection() -> Arc<dyn Cluster> {
        let namespace = |name: &str| Namespace {
            metadata: ObjectMeta {
                name: Some(name.to_owned()),
                ..ObjectMeta::default()
            },
            ..Namespace::default()
        };
        Arc::new(MemoryCluster::new(State {
            namespaces: vec![namespace("one"), namespace("two")],
            ..State::default()
        }))
    }

    #[tokio::test(start_paused = true)]
    async fn only_simultaneous_reads_of_the_same_project_and_connection_share_a_projection() {
        let reads = Reads::default();
        let first = connection();
        let second = connection();
        let (project, rollout, trace, other, another) = tokio::join!(
            reads.get(&first, "one", Timestamp::now),
            reads.get(&first, "one", Timestamp::now),
            reads.get(&first, "one", Timestamp::now),
            reads.get(&second, "one", Timestamp::now),
            reads.get(&first, "two", Timestamp::now),
        );
        let project = project.unwrap();
        assert!(Arc::ptr_eq(&project, &rollout.unwrap()));
        assert!(Arc::ptr_eq(&project, &trace.unwrap()));
        assert!(!Arc::ptr_eq(&project, &other.unwrap()));
        assert!(!Arc::ptr_eq(&project, &another.unwrap()));
        let fresh = reads.get(&first, "one", Timestamp::now).await.unwrap();
        assert!(!Arc::ptr_eq(&project, &fresh));
        assert!(reads.waiting.lock().await.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_read_past_the_bound_waits_for_its_turn() {
        use std::sync::atomic::AtomicUsize;
        use std::sync::atomic::Ordering::SeqCst;
        let reads = Reads::default();
        let (open, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let read = async || {
            most.fetch_max(open.fetch_add(1, SeqCst) + 1, SeqCst);
            tokio::time::sleep(TURN / 2).await;
            open.fetch_sub(1, SeqCst);
        };
        futures_util::future::join_all((0..3 * TURNS).map(|_| reads.in_turn(read()))).await;
        assert!(most.into_inner() <= TURNS);
    }

    #[tokio::test(start_paused = true)]
    async fn reads_that_hang_hold_up_the_others_for_one_turn() {
        let reads = Reads::default();
        let hanging = (0..TURNS).map(|_| reads.in_turn(std::future::pending::<()>()));
        let cluster = connection();
        let next = async {
            // Behind the ones that hang.
            tokio::task::yield_now().await;
            let started = tokio::time::Instant::now();
            assert!(reads.get(&cluster, "one", Timestamp::now).await.is_ok());
            started.elapsed()
        };
        tokio::select! {
            biased;
            _ = futures_util::future::join_all(hanging) => {}
            waited = next => assert!((TURN..2 * TURN).contains(&waited), "{waited:?}"),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn leaving_the_page_releases_the_connection() {
        let reads = Reads::default();
        let cluster = connection();
        let request = reads.get(&cluster, "one", Timestamp::now);
        assert!(
            tokio::time::timeout(Duration::from_millis(1), request)
                .await
                .is_err()
        );
        assert_eq!(Arc::strong_count(&cluster), 1);
        assert!(reads.get(&cluster, "one", Timestamp::now).await.is_ok());
        assert!(reads.waiting.lock().await.is_empty());
    }
}
