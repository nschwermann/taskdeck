//! The OpenAPI document, generated from the handlers and the `taskdeck_core::api` types.
//!
//! `taskdeck-server openapi` prints it, and `api/openapi.yaml` is that output
//! checked in. A test fails when the two differ, so the published contract
//! can't drift from the code.

use taskdeck_core::DueDate;
use taskdeck_core::api::{Problem, StatusFilter};
use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi, ToResponse};

use crate::http;

/// 400: the body, path or query could not be parsed.
#[derive(ToResponse)]
#[response(
    description = "The request could not be parsed",
    content_type = "application/problem+json"
)]
pub struct BadRequest(#[allow(dead_code)] Problem);

/// 404: no live resource has that id.
#[derive(ToResponse)]
#[response(description = "No such resource", content_type = "application/problem+json")]
pub struct NotFound(#[allow(dead_code)] Problem);

/// 409: the request clashes with existing data.
#[derive(ToResponse)]
#[response(
    description = "Conflicts with existing data",
    content_type = "application/problem+json"
)]
pub struct Conflict(#[allow(dead_code)] Problem);

/// 422: the input broke a rule; `field` names the input.
#[derive(ToResponse)]
#[response(
    description = "The input broke a rule; `field` names it",
    content_type = "application/problem+json"
)]
pub struct Invalid(#[allow(dead_code)] Problem);

/// 401: added to every authenticated operation by [`SecurityAddon`].
#[derive(ToResponse)]
#[response(
    description = "A valid bearer token is required",
    content_type = "application/problem+json"
)]
pub struct Unauthorized(#[allow(dead_code)] Problem);

/// 403: the token may not do this.
#[derive(ToResponse)]
#[response(
    description = "This token may not do that",
    content_type = "application/problem+json"
)]
pub struct Forbidden(#[allow(dead_code)] Problem);

/// 502: Google failed or refused.
#[derive(ToResponse)]
#[response(
    description = "Google failed or refused",
    content_type = "application/problem+json"
)]
pub struct BadGateway(#[allow(dead_code)] Problem);

/// 502: Claude failed, or answered with something unusable.
#[derive(ToResponse)]
#[response(
    description = "Claude failed, or answered with something unusable",
    content_type = "application/problem+json"
)]
pub struct ClaudeFailed(#[allow(dead_code)] Problem);

/// 429: a limit was reached; try again later.
#[derive(ToResponse)]
#[response(
    description = "A limit was reached; try again later",
    content_type = "application/problem+json"
)]
pub struct TooManyRequests(#[allow(dead_code)] Problem);

/// 503: the server isn't set up for this.
#[derive(ToResponse)]
#[response(
    description = "The server isn't set up for this",
    content_type = "application/problem+json"
)]
pub struct Unavailable(#[allow(dead_code)] Problem);

/// The Taskdeck API document.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Taskdeck API",
        version = "1.0.0",
        description = "A small, self-hosted task API for one person and their agents.\n\n\
            Authenticate with `Authorization: Bearer <token>`. Errors are RFC 9457 problem \
            details. Keep a local copy in sync with `GET /v1/changes`.",
        license(name = "MIT", identifier = "MIT"),
    ),
    paths(
        http::health,
        http::lists::all, http::lists::get, http::lists::create, http::lists::update, http::lists::delete,
        http::lists::apply,
        http::tasks::all, http::tasks::get, http::tasks::create, http::tasks::update, http::tasks::delete,
        http::tasks::complete, http::tasks::reopen, http::tasks::skip, http::tasks::move_task,
        http::tasks::events, http::tasks::record_event,
        http::projects::all, http::projects::get, http::projects::create,
        http::projects::update, http::projects::delete,
        http::categories::all, http::categories::get, http::categories::create,
        http::categories::update, http::categories::delete,
        http::blocks::all, http::blocks::get, http::blocks::create, http::blocks::update,
        http::blocks::delete, http::blocks::skip, http::blocks::agenda,
        http::calendar::status, http::calendar::connect, http::calendar::disconnect,
        http::calendar::calendars, http::calendar::set_read, http::calendar::events,
        http::plan::status, http::plan::plan,
        http::changes::since,
    ),
    components(
        schemas(Problem, StatusFilter, DueDate),
        responses(
            BadRequest, NotFound, Conflict, Invalid, Unauthorized, Forbidden, BadGateway,
            ClaudeFailed, TooManyRequests, Unavailable,
        ),
    ),
    modifiers(&SecurityAddon, &OptionalBodies),
    security(("bearer" = [])),
    tags(
        (name = "tasks", description = "Tasks and subtasks"),
        (name = "lists", description = "Task lists"),
        (name = "projects", description = "Projects a task can belong to"),
        (name = "categories", description = "Categories a task can belong to"),
        (name = "blocks", description = "Time blocks, and the agenda of a day"),
        (name = "calendar", description = "Google Calendar: the person's events, and blocks written to it"),
        (name = "plan", description = "Claude's proposed plan for a day"),
        (name = "sync", description = "Keeping a local copy up to date"),
        (name = "meta", description = "Server status"),
    ),
)]
pub struct ApiDoc;

/// Registers the bearer scheme and adds a 401 response to every operation
/// that requires it.
struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(
                HttpBuilder::new()
                    .scheme(HttpAuthScheme::Bearer)
                    .description(Some("A token from `taskdeck-server token create`"))
                    .build(),
            ),
        );
        for (path, item) in &mut openapi.paths.paths {
            if !path.starts_with("/v1/") {
                continue;
            }
            for operation in [
                &mut item.get,
                &mut item.post,
                &mut item.put,
                &mut item.patch,
                &mut item.delete,
            ]
            .into_iter()
            .flatten()
            {
                operation.responses.responses.insert(
                    "401".to_owned(),
                    utoipa::openapi::Ref::from_response_name("Unauthorized").into(),
                );
            }
        }
    }
}

/// Marks the bodies of the operations that accept none at all as optional.
/// (`Option<T>` as a body would be a `oneOf` with null, which the Swift
/// generator drops.)
struct OptionalBodies;

/// Operations whose body may be left out; see `http::OptionalJson`.
const OPTIONAL_BODIES: &[&str] = &["completeTask", "reopenTask", "skipTask"];

impl Modify for OptionalBodies {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        for item in openapi.paths.paths.values_mut() {
            let Some(operation) = item.post.as_mut() else {
                continue;
            };
            if operation
                .operation_id
                .as_deref()
                .is_some_and(|id| OPTIONAL_BODIES.contains(&id))
                && let Some(body) = operation.request_body.as_mut()
            {
                body.required = Some(utoipa::openapi::Required::False);
            }
        }
    }
}

/// The document as YAML, exactly as checked in to `api/openapi.yaml`.
pub fn yaml() -> String {
    ApiDoc::openapi()
        .to_yaml()
        .expect("the OpenAPI document always serializes")
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::ApiDoc;
    use utoipa::OpenApi;

    /// Collects every `$ref` in the document.
    fn refs<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
        match value {
            Value::Object(map) => {
                for (key, value) in map {
                    match (key.as_str(), value) {
                        ("$ref", Value::String(target)) => out.push(target),
                        _ => refs(value, out),
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|item| refs(item, out)),
            _ => {}
        }
    }

    /// utoipa only registers schemas it reaches through bodies, so a type used
    /// only as a query parameter can leave a dangling `$ref`, which client
    /// generators reject.
    #[test]
    fn every_reference_resolves() {
        let document = serde_json::to_value(ApiDoc::openapi()).unwrap();
        let mut found = Vec::new();
        refs(&document, &mut found);
        assert_ne!(found.len(), 0, "the document has references");
        for target in found {
            let pointer = target.strip_prefix('#').expect("only local references");
            assert!(document.pointer(pointer).is_some(), "dangling reference {target}");
        }
    }

    /// The Swift generator skips `oneOf` schemas that include `null`, silently
    /// dropping the property, so nullable fields must use `type: [T, "null"]`.
    #[test]
    fn nullable_fields_avoid_one_of_null() {
        assert!(
            !super::yaml().contains("- type: 'null'"),
            "found a oneOf with null"
        );
    }
}
