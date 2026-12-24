//! Batch simultaneous overview requests before the first LIST. Never share an in-flight
//! or completed snapshot with a later request, even on the same connection.

use std::sync::{Arc, Weak};
use std::time::Duration;

use tokio::sync::{Mutex, OnceCell};

use super::{ApiError, Cluster, ProjectRead, Timestamp, read};

/// Requests about to read a project together, scoped to one API instance.
#[derive(Debug, Default)]
pub struct Reads {
    // Only callers own a batch. Cancelling every request drops the connection and the read.
    waiting: Mutex<Vec<Weak<Batch>>>,
}

struct Batch {
    connection: Arc<dyn Cluster>,
    project: String,
    result: OnceCell<Result<Arc<ProjectRead>, ApiError>>,
}

impl Reads {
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
                read(connection.as_ref(), project, clock())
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
