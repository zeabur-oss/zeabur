//! What is read about one service (workload) of a project: its releases, rollout, usage and more.

pub(crate) mod cron;
pub mod direct;
pub mod evidence;
pub mod failure;
pub mod logs;
pub mod metrics;
pub mod proxy;
pub mod releases;
pub mod request_log;
pub mod requests;
pub mod response;
pub mod rollout;
pub mod runs;
pub(crate) mod store;
pub mod trace;

#[cfg(test)]
mod tests {
    use zeabur_model::{Health, PodCause, ServiceStatus, StatusWord};

    /// The web e2e stubs this state from `web/e2e/server/crashing.json`.
    #[test]
    fn a_service_whose_last_run_ended_with_an_error_matches_the_web_fixture() {
        let status = ServiceStatus {
            health: Health::Fail,
            word: StatusWord::Failing,
            reason: Some("Error".to_owned()),
            cause: PodCause::of(Some("Error"), false),
        };
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../web/e2e/server/crashing.json")).unwrap();
        assert_eq!(serde_json::json!({ "status": status }), fixture);
    }
}
