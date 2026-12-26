//! A project's events.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use axum::extract::RawQuery;
use utoipa::IntoParams;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::ClusterExt as _;
use zeabur_kube::k8s_openapi::api::events::v1::Event;
use zeabur_model::{ObjectReference, id};

use crate::error::{ApiError, Problems, list_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::Person;
use crate::query::{EventQuery, LimitParams};
use crate::views::{EventList, EventView, WarningKind};

/// The parameters of the events list (for the description; parsed by [`EventQuery`]).
#[expect(
    dead_code,
    reason = "describes the parameters in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, Default, IntoParams)]
#[into_params(parameter_in = Query, rename_all = "camelCase")]
pub(crate) struct EventParams {
    /// Only events about these objects, each as `<kind>/<name>`, separated by commas
    /// (`Deployment/web,pod/web-1`; the kind in any case).
    regarding: Option<String>,
}

/// Events in a project, the newest `limit` of them (100 by default; see [`crate::query`]).
///
/// Ordered by when they last happened, newest first (events that say nothing about when last),
/// then by name. `totalSize` counts every event that matched, also those past the limit.
#[utoipa::path(get, path = "/api/v1/projects/{project}/events", tag = "projects",
    operation_id = "listProjectEvents",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"), EventParams, LimitParams),
    responses((status = 200, body = EventList), Problems<400>,
              Problems<403>))]
pub(crate) async fn events(
    Person(cluster): Person,
    Path(project): Path<String>,
    RawQuery(query): RawQuery,
) -> Result<Json<EventList>, ApiError> {
    let query = EventQuery::parse(query.as_deref(), &["regarding"])?;
    let regarding = query
        .filters
        .get("regarding")
        .map(|text| objects(text))
        .transpose()?;
    let events = cluster.list::<Event>(Some(&project)).await.map_err(|e| {
        read_problem(
            e,
            &format!("events in project {project}"),
            list_read("events.k8s.io", "events", Some(&project)),
        )
    })?;
    let mut keyed: Vec<(EventKey, EventView)> = events
        .iter()
        .map(|e| (event_key(e), event_view(&project, e)))
        .filter(|(_, view)| {
            regarding.as_ref().is_none_or(|objects| {
                view.regarding.as_ref().is_some_and(|r| {
                    objects.contains(&(r.kind.to_ascii_lowercase(), r.name.clone()))
                })
            })
        })
        .collect();
    keyed.sort_by(|a, b| newest_first(&a.0, &b.0));
    let total_size = keyed.len();
    Ok(Json(EventList {
        items: keyed
            .into_iter()
            .take(query.limit)
            .map(|(_, view)| view)
            .collect(),
        total_size,
    }))
}

/// The kinds (in lower case) and names in `text`, a comma-separated list of `<kind>/<name>`.
fn objects(text: &str) -> Result<BTreeSet<(String, String)>, ApiError> {
    text.split(',')
        .map(|object| {
            object
                .split_once('/')
                .filter(|(kind, name)| !kind.is_empty() && !name.is_empty())
                .map(|(kind, name)| (kind.to_ascii_lowercase(), name.to_owned()))
                .ok_or_else(|| {
                    ApiError::from(Problem::new(
                        Kind::BadRequest,
                        format!("`regarding` must be `<kind>/<name>`, such as `pod/web-1`, not {object:?}."),
                    ))
                })
        })
        .collect()
}

/// An event's place in the list: when it last happened (seconds and nanoseconds since the Unix
/// epoch) and its name.
pub(crate) type EventKey = (Option<(i64, i32)>, String);

/// Newest first, events without a time last, then by name.
pub(crate) fn newest_first(a: &EventKey, b: &EventKey) -> Ordering {
    match (&a.0, &b.0) {
        (Some(x), Some(y)) => y.cmp(x),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
    .then_with(|| a.1.cmp(&b.1))
}

pub(crate) fn event_key(event: &Event) -> EventKey {
    let time = last_seen(event).map(|t| (t.as_second(), t.subsec_nanosecond()));
    (time, event.metadata.name.clone().unwrap_or_default())
}

/// When an event last happened. Events written through the core/v1 API have no `series` or
/// `eventTime`; their times are in the deprecated fields.
pub(crate) fn last_seen(event: &Event) -> Option<zeabur_kube::k8s_openapi::jiff::Timestamp> {
    event
        .series
        .as_ref()
        .map(|s| s.last_observed_time.0)
        .or_else(|| event.deprecated_last_timestamp.as_ref().map(|t| t.0))
        .or_else(|| event.event_time.as_ref().map(|t| t.0))
}

pub(crate) fn event_view(project: &str, event: &Event) -> EventView {
    let regarding = event.regarding.as_ref().and_then(|r| {
        Some(ObjectReference {
            field_path: r.field_path.clone(),
            ..ObjectReference::complete(
                r.api_version.as_deref().unwrap_or("v1"),
                r.kind.as_deref()?,
                r.namespace.as_deref(),
                r.name.as_deref()?,
            )
        })
    });
    // Events written through the core/v1 API have no `series`; their count is in the
    // deprecated field.
    let count = event
        .series
        .as_ref()
        .map(|s| s.count)
        .or(event.deprecated_count)
        .unwrap_or(1);
    let name = event.metadata.name.as_deref().unwrap_or_default();
    let r#type = event.type_.clone().unwrap_or_default();
    let reason = event.reason.clone().unwrap_or_default();
    let note = event.note.clone().unwrap_or_default();
    EventView {
        id: id::event(project, name),
        origin: ObjectReference::complete("events.k8s.io/v1", "Event", Some(project), name),
        regarding,
        warning: Some(WarningKind::of(&reason, &note))
            .filter(|&kind| r#type == "Warning" || kind == WarningKind::ImagePull),
        r#type,
        reason,
        note,
        count,
        last_seen_at: last_seen(event),
        reporter: event.reporting_controller.clone().or_else(|| {
            event
                .deprecated_source
                .as_ref()
                .and_then(|s| s.component.clone())
        }),
    }
}
