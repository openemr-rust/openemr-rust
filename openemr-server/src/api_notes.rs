//! The standard API's patient message and transaction routes
//! (`AP6.113`–`AP6.118`), as OpenEMR's `MessageRestController` and
//! `TransactionRestController` answer them.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::notes::{self, Message, Of, Transaction};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::api::{failure, server_error};
use crate::api_records::{collection_links, processing, query_parameters, with_site};
use crate::api_soap::nothing;
use crate::api_validate::{Chain, Rule, body_fields, mysql_number, php_string, validate};
use crate::referral_save::after_save;

type Fields = Map<String, Value>;
type Answer = Result<Response, Response>;

/// A transaction's fields and the body member each is written from;
/// `refer_from` and `refer_to` come from the `Npi` members.
const TRANSACTION_FIELDS: [(&str, &str); 11] = [
    ("body", "body"),
    ("refer_date", "referralDate"),
    ("refer_diag", "referDiagnosis"),
    ("refer_from", "referByNpi"),
    ("refer_to", "referToNpi"),
    ("refer_risk_level", "riskLevel"),
    ("refer_vitals", "includeVitals"),
    ("refer_authorization", "authorization"),
    ("refer_visits", "visits"),
    ("refer_validFrom", "validFrom"),
    ("refer_validThrough", "validThrough"),
];

fn db(error: openemr_db::Error) -> Response {
    crate::work::failed(error)
}

/// The number MySQL reads from an id's `text`, when it is a whole one.
fn id_of(text: &str) -> Option<i64> {
    let number = mysql_number(text);
    (number.fract() == 0.0)
        .then(|| format!("{number:.0}").parse().ok())
        .flatten()
}

/// The patient a new row would be filed under (`AP6.118`).
async fn filed_under(conn: &mut PgConnection, text: &str) -> Result<Option<i64>, Response> {
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let Some(pid) = digits.then(|| text.parse().ok()).flatten() else {
        return Ok(None);
    };
    let known = notes::patient_exists(conn, pid).await.map_err(db)?;
    Ok(known.then_some(pid))
}

/// The refusal of a body by `chains`, alone (`validationHandler`).
fn refused(chains: &[Chain], fields: &Fields) -> Result<Option<Fields>, Response> {
    let messages = validate(chains, fields).map_err(|_| server_error())?;
    Ok((!messages.is_empty()).then_some(messages))
}

/// The message a body writes, or the answer refusing it (`AP6.113`).
fn message(body: &[u8]) -> Result<Message, Response> {
    let fields = body_fields(body);
    let between = |min, max| vec![Rule::LengthBetween(min, max)];
    let chains = [
        Chain::required("body", between(2, 65_535)),
        Chain::required("to", between(2, 255)),
        Chain::required("from", between(2, 255)),
        Chain::required("groupname", between(2, 255)),
        Chain::required("title", between(2, 255)),
        Chain::required("message_status", between(2, 20)),
    ];
    if let Some(messages) = refused(&chains, &fields)? {
        return Err((StatusCode::BAD_REQUEST, Json(messages)).into_response());
    }
    let text = |key: &str| fields.get(key).and_then(php_string).unwrap_or_default();
    Ok(Message {
        text: text("body"),
        from: text("from"),
        to: text("to"),
        group: text("groupname"),
        title: text("title"),
        status: text("message_status"),
    })
}

/// `POST /api/patient/:pid/message` (`AP6.114`).
///
/// # Errors
///
/// The answer to a refused body, or to a database failure.
pub async fn add_message(conn: &mut PgConnection, pid: &str, body: &[u8]) -> Answer {
    let message = message(body)?;
    let Some(pid) = filed_under(conn, pid).await? else {
        return Ok(nothing());
    };
    let id = notes::add(conn, pid, &message).await.map_err(db)?;
    Ok((StatusCode::CREATED, Json(json!({"mid": id}))).into_response())
}

/// `PUT /api/patient/:pid/message/:mid` (`AP6.114`).
///
/// # Errors
///
/// The answer to a refused body, or to a database failure.
pub async fn change_message(conn: &mut PgConnection, pid: &str, mid: &str, body: &[u8]) -> Answer {
    let message = message(body)?;
    if let (Some(pid), Some(id)) = (id_of(pid), id_of(mid)) {
        notes::append(conn, pid, id, &message).await.map_err(db)?;
    }
    Ok(Json(json!({"mid": mid})).into_response())
}

/// `DELETE /api/patient/:pid/message/:mid` (`AP6.114`).
///
/// # Errors
///
/// The answer to a database failure.
pub async fn delete_message(conn: &mut PgConnection, pid: &str, mid: &str) -> Answer {
    if let (Some(pid), Some(id)) = (id_of(pid), id_of(mid)) {
        notes::delete(conn, pid, id).await.map_err(db)?;
    }
    Ok(Json(true).into_response())
}

/// Where a list's links point.
pub struct Links<'a> {
    /// `site_addr_oath`.
    pub site_address: &'a str,
    /// The site.
    pub site: &'a str,
    /// The request's path.
    pub path: &'a str,
    /// The raw query.
    pub query: Option<&'a str>,
}

impl Links<'_> {
    fn value(&self) -> Value {
        let parameters = with_site(query_parameters(self.query), self.site);
        collection_links(self.site_address, self.path, &parameters)
    }
}

/// `GET /api/patient/:pid/transaction` (`AP6.115`).
///
/// # Errors
///
/// The answer to a database failure.
pub async fn transactions(conn: &mut PgConnection, pid: &str, links: &Links<'_>) -> Answer {
    let rows = match id_of(pid) {
        Some(pid) => notes::transactions(conn, Of::Patient(pid))
            .await
            .map_err(db)?,
        None => Vec::new(),
    };
    let data = if rows.is_empty() {
        json!([])
    } else {
        json!([rows])
    };
    Ok(processing(StatusCode::OK, json!([]), data, links.value()))
}

/// The refusal of a new transaction, if any (`AP6.116`, `AP6.118`).
fn transaction_refusal(fields: &Fields, kind: &str) -> Result<Option<Fields>, Response> {
    let mut chains = Vec::new();
    if kind == "LBTref" {
        chains.push(Chain::required("referralDate", vec![Rule::Date]));
        chains.push(Chain::required("body", vec![Rule::LengthBetween(2, 150)]));
        chains.push(Chain::required("groupname", vec![Rule::IsString]));
        chains.push(Chain::required("referByNpi", vec![Rule::IsString]));
    }
    if let Some(messages) = refused(&chains, fields)? {
        return Ok(Some(messages));
    }
    // OpenEMR's column takes no null.
    let present = fields.get("groupname").and_then(php_string).is_some();
    Ok((!present).then(|| {
        Map::from_iter([(
            "groupname".to_owned(),
            json!({"Required::NON_EXISTENT_KEY": "groupname must be provided, but does not exist"}),
        )])
    }))
}

/// The value of each transaction field the body gives (`AP6.116`).
async fn values(
    conn: &mut PgConnection,
    fields: &Fields,
) -> Result<Vec<(&'static str, Option<String>)>, Response> {
    let mut out = Vec::new();
    for (name, member) in TRANSACTION_FIELDS {
        let given = fields.get(member).and_then(php_string);
        let value = match name {
            "refer_from" | "refer_to" => match given {
                Some(npi) => notes::user_with_npi(conn, &npi)
                    .await
                    .map_err(db)?
                    .map(|id| id.to_string()),
                None => None,
            },
            "refer_risk_level" => Some(given.unwrap_or_default().to_ascii_lowercase()),
            _ => given,
        };
        out.push((name, value));
    }
    Ok(out)
}

/// `POST /api/patient/:pid/transaction` (`AP6.116`).
///
/// # Errors
///
/// The answer to a refused body, or to a database failure.
pub async fn add_transaction(
    conn: &mut PgConnection,
    (pid, username): (&str, &str),
    body: &[u8],
    links: &Links<'_>,
) -> Answer {
    let fields = body_fields(body);
    let kind = fields.get("type").and_then(php_string).unwrap_or_default();
    if kind.is_empty() || kind == "0" {
        return Err(failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "type is not valid",
            0,
        ));
    }
    if let Some(messages) = transaction_refusal(&fields, &kind)? {
        return Ok(processing(
            StatusCode::BAD_REQUEST,
            Value::Object(messages),
            json!([]),
            json!([]),
        ));
    }
    let Some(pid) = filed_under(conn, pid).await? else {
        return Ok(nothing());
    };
    let values = values(conn, &fields).await?;
    let new = Transaction {
        pid,
        title: &kind,
        group: &fields
            .get("groupname")
            .and_then(php_string)
            .unwrap_or_default(),
        user: username,
    };
    let id = notes::create(conn, &new, &values).await.map_err(db)?;
    after_save(conn, id, username).await.map_err(db)?;
    Ok(processing(
        StatusCode::CREATED,
        json!([]),
        json!([{"id": id, "form_id": id}]),
        links.value(),
    ))
}

/// `PUT /api/transaction/:tid` (`AP6.117`).
///
/// # Errors
///
/// The answer to a database failure.
pub async fn change_transaction(
    conn: &mut PgConnection,
    (tid, username): (&str, &str),
    body: &[u8],
) -> Answer {
    let fields = body_fields(body);
    let rows = match id_of(tid) {
        Some(id) => {
            let changed: Vec<_> = values(conn, &fields)
                .await?
                .into_iter()
                .filter_map(|(name, value)| {
                    Some((name, value.filter(|v| !v.is_empty() && v != "0")?))
                })
                .collect();
            notes::change(conn, id, &changed).await.map_err(db)?;
            after_save(conn, id, username).await.map_err(db)?;
            notes::transactions(conn, Of::Form(id)).await.map_err(db)?
        }
        None => Vec::new(),
    };
    Ok(processing(
        StatusCode::OK,
        json!([]),
        json!(rows),
        json!([]),
    ))
}
