//! The `api` event of each standard API request (`AU5.16`–`AU5.19`), as
//! OpenEMR's `ApiResponseLoggerListener` writes it.

use std::net::SocketAddr;

use axa::AppContext;
use axum::body::{Body, to_bytes};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse as _, Response};
use openemr_db::audit::{self, Api};
use openemr_db::login::global;
use sqlx::PgPool;

use crate::api::server_error;
use crate::api_log_redact;
use crate::auth::client_of;
use crate::oauth::oauth_error;

/// Who asked, and the resource the request reached.
#[derive(Debug, Clone, Default)]
pub struct Who {
    /// `users.id`; 0 for a refused request.
    pub user_id: i64,
    /// The user's name.
    pub username: String,
    /// The user's group.
    pub group: String,
    /// The OAuth 2 client.
    pub client_id: String,
    /// The matched route's resource (`AU5.17`).
    pub resource: String,
}

/// The request as it came.
#[derive(Debug, Clone)]
pub struct Asked {
    /// The method.
    pub method: Method,
    /// The path and query as sent.
    pub url: String,
    /// The client as the audit log names it (`AC4.41`).
    pub ip: String,
    /// The `Content-Type` header.
    pub content_type: Option<String>,
}

const JSON_TYPES: [&str; 2] = ["application/json", "application/fhir+json"];

/// Whether a request body of this `Content-Type` is stored (`AU5.18`).
fn request_stored(content_type: Option<&str>) -> bool {
    let media = content_type
        .and_then(|v| v.split(';').next())
        .map(str::trim);
    media.is_some_and(|m| JSON_TYPES.contains(&m) || m == "application/x-www-form-urlencoded")
}

/// Whether a response with these headers is stored (`AU5.18`): JSON, and not
/// a file sent for download.
fn response_stored(headers: &HeaderMap) -> bool {
    !headers.contains_key(header::CONTENT_DISPOSITION)
        && headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| JSON_TYPES.contains(&v))
}

/// Bytes as PostgreSQL text can hold them (`AU5.18`).
fn stored(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace('\0', "\u{fffd}")
}

async fn written(
    pool: &PgPool,
    who: &Who,
    asked: &Asked,
    body: &[u8],
    answer: (&HeaderMap, &[u8]),
) -> Result<(), openemr_db::Error> {
    let mut conn = pool.acquire().await?;
    let option = global(&mut conn, "api_log_option", "2").await?;
    let option: i64 = option.trim().parse().unwrap_or(0);
    if option <= 0 {
        return Ok(());
    }
    let full = option != 1;
    let (headers, answered) = answer;
    let kept = |wanted: bool, bytes: &[u8]| if wanted { stored(bytes) } else { String::new() };
    let api = Api {
        user_id: who.user_id,
        client_id: who.client_id.clone(),
        patient_id: 0,
        ip_address: asked.ip.clone(),
        method: asked.method.to_string(),
        request: who.resource.clone(),
        request_url: Some(stored(api_log_redact::url(&asked.url).as_bytes())),
        request_body: Some(api_log_redact::request(
            &asked.url,
            kept(full && request_stored(asked.content_type.as_deref()), body),
        )),
        response: Some(api_log_redact::response(
            &asked.url,
            kept(full && response_stored(headers), answered),
        )),
    };
    audit::api_event(&mut conn, &who.username, &who.group, &api).await?;
    Ok(())
}

/// Audit each request to the authorization server (`AU5.21`), around its
/// handler.
pub async fn oauth(State(ctx): State<AppContext>, request: Request, next: Next) -> Response {
    let path = request.uri().path();
    if !path.starts_with("/oauth2/default/") {
        return next.run(request).await;
    }
    let (parts, body) = request.into_parts();
    let peer = parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0);
    let asked = Asked {
        method: parts.method.clone(),
        url: parts
            .uri
            .path_and_query()
            .map_or_default(|p| p.as_str().to_owned()),
        ip: client_of(peer, &parts.headers).display(),
        content_type: parts
            .headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned),
    };
    let Ok(body) = to_bytes(body, ctx.config.http.body_limit).await else {
        let refused = StatusCode::PAYLOAD_TOO_LARGE.into_response();
        return record(&ctx.db, &Who::default(), &asked, &[], refused).await;
    };
    if crate::nul::is_in(parts.uri.query(), &body) {
        let text = "The request holds a NUL character";
        let refused = oauth_error(StatusCode::BAD_REQUEST, "invalid_request", text, None);
        return record(&ctx.db, &Who::default(), &asked, &body, refused).await;
    }
    let request = Request::from_parts(parts, Body::from(body.clone()));
    // A task of its own, as for the API (`AU5.19`).
    let work = tokio::spawn(async move {
        let answer = crate::work::unpanicked(next.run(request))
            .await
            .unwrap_or_else(server_error);
        record(&ctx.db, &Who::default(), &asked, &body, answer).await
    });
    work.await.unwrap_or_else(crate::work::failed)
}

/// Write the request's event and give back its answer; a `GET` whose event
/// cannot be written is refused (`AU5.19`).
pub async fn record(
    pool: &PgPool,
    who: &Who,
    asked: &Asked,
    body: &[u8],
    answer: Response,
) -> Response {
    let (parts, answered) = answer.into_parts();
    // AU5.18 excludes file downloads and non-JSON bodies. Never drain a
    // streaming response just to discard its contents before auditing it.
    let (answered, bytes) = if response_stored(&parts.headers) {
        let Ok(bytes) = to_bytes(answered, usize::MAX).await else {
            return server_error();
        };
        (Body::from(bytes.clone()), bytes)
    } else {
        (answered, axum::body::Bytes::new())
    };
    if let Err(error) = written(pool, who, asked, body, (&parts.headers, &bytes)).await {
        tracing::error!(%error, "API request not audited");
        if asked.method == Method::GET {
            return server_error();
        }
    }
    Response::from_parts(parts, answered)
}

#[cfg(test)]
mod tests {
    use super::{
        Asked, HeaderMap, Method, StatusCode, Who, header, record, request_stored, response_stored,
        stored,
    };
    use axum::response::IntoResponse as _;

    /// AU5.19: data goes out only with its event; a change that was made is
    /// not denied.
    #[tokio::test]
    async fn only_a_get_is_refused_when_its_event_cannot_be_written() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://openemr:unused@127.0.0.1:1/none")
            .expect("lazy pool");
        pool.close().await;
        for (method, status, kept) in [
            (Method::GET, StatusCode::INTERNAL_SERVER_ERROR, false),
            (Method::POST, StatusCode::CREATED, true),
            (Method::PUT, StatusCode::CREATED, true),
            (Method::DELETE, StatusCode::CREATED, true),
        ] {
            let asked = Asked {
                method: method.clone(),
                url: "/apis/default/api/patient".to_owned(),
                ip: "127.0.0.1".to_owned(),
                content_type: None,
            };
            let answer = (StatusCode::CREATED, "the data").into_response();
            let given = record(&pool, &Who::default(), &asked, &[], answer).await;
            assert_eq!(given.status(), status, "{method}");
            let body = axum::body::to_bytes(given.into_body(), 1 << 16)
                .await
                .expect("body");
            assert_eq!(body.as_ref() == b"the data", kept, "{method}");
        }
    }

    #[test]
    fn only_json_and_form_bodies_are_stored() {
        for kept in [
            "application/json",
            "application/json; charset=utf-8",
            "application/fhir+json",
            "application/x-www-form-urlencoded",
        ] {
            assert!(request_stored(Some(kept)), "{kept}");
        }
        for left in [
            "multipart/form-data; boundary=x",
            "text/plain",
            "Application/JSON",
            "",
        ] {
            assert!(!request_stored(Some(left)), "{left}");
        }
        assert!(!request_stored(None));
    }

    #[test]
    fn a_downloaded_file_is_not_stored() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::CONTENT_TYPE,
            "application/json".parse().expect("value"),
        );
        assert!(response_stored(&headers));
        headers.insert(
            header::CONTENT_DISPOSITION,
            "attachment".parse().expect("value"),
        );
        assert!(!response_stored(&headers));
    }

    #[test]
    fn a_nul_is_replaced() {
        assert_eq!(stored(b"a\0b"), "a\u{fffd}b");
    }
}
