//! The standard API's insurance company routes (`AP6.87`–`AP6.91`), as
//! OpenEMR's `InsuranceCompanyRestController` answers them
//! (`src/RestControllers/InsuranceCompanyRestController.php`).

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::insurance_companies::{self as companies, Address, Search};
use openemr_db::records::{self, Filter, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::server_error;
use crate::api_patients::paged_links;
use crate::api_records::processing;
use crate::api_soap::nothing;
use crate::api_validate::{
    Chain, Rule, body_fields, is_numeric, mysql_number, php_string, validate,
};

type Fields = Map<String, Value>;

/// The address members, in `AddressData`'s order, then `plus_four`.
const ADDRESS: [&str; 7] = [
    "line1",
    "line2",
    "city",
    "state",
    "zip",
    "country",
    "plus_four",
];

/// The company columns a write takes from the body.
const COLUMNS: [&str; 8] = [
    "name",
    "attn",
    "cms_id",
    "ins_type_code",
    "x12_receiver_id",
    "x12_default_partner_id",
    "alt_cms_id",
    "cqm_sop",
];

/// A query's search parameters: each name with its values, keyed as PHP
/// keys an array, and whether it was given as one.
pub(crate) type Parameters = Vec<(String, bool, Vec<(String, String)>)>;

/// The query as PHP reads it: `name[]` and `name[key]` make an array, and
/// a repeated plain name keeps its last value.
pub(crate) fn parameters(raw: Option<&str>) -> Parameters {
    let mut out: Parameters = Vec::new();
    for (name, value) in form_urlencoded::parse(raw.unwrap_or("").as_bytes()) {
        let name = name.replace(['.', ' '], "_");
        let (name, key) = match name.strip_suffix(']').and_then(|n| n.split_once('[')) {
            Some((name, key)) => (name.to_owned(), Some(key.to_owned())),
            None => (name, None),
        };
        let at = out
            .iter()
            .position(|(n, ..)| *n == name)
            .unwrap_or_else(|| {
                out.push((name, key.is_some(), Vec::new()));
                out.len() - 1
            });
        let (_, is_array, values) = &mut out[at];
        if *is_array != key.is_some() {
            *is_array = key.is_some();
            values.clear();
        }
        let key = match key {
            Some(key) if key.is_empty() => values.len().to_string(),
            Some(key) => key,
            None => String::new(),
        };
        match values.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = value.into_owned(),
            None => values.push((key, value.into_owned())),
        }
    }
    out
}

/// The searches `parameters` make; `None` for a name that is not one, or
/// a `uuid` that is none (`AP6.87`).
fn searches(parameters: &Parameters) -> Option<Vec<Search>> {
    let mut out = Vec::new();
    for (name, _, values) in parameters {
        let texts = values.iter().map(|(_, v)| v.clone());
        // A token's value is what follows its last `|`.
        let tokens = texts
            .clone()
            .map(|v| v.rsplit('|').next().unwrap_or_default().to_owned());
        out.push(match name.as_str() {
            "uuid" => Search::Uuids(
                tokens
                    .map(|v| Uuid::parse_str(&v).ok())
                    .collect::<Option<_>>()?,
            ),
            "name" => Search::Name(texts.collect()),
            "cms_id" => Search::Exact("cms_id", texts.collect()),
            "alt_cms_id" => Search::Exact("alt_cms_id", texts.collect()),
            "ins_type_code" => {
                Search::Number("ins_type_code", tokens.map(|v| mysql_number(&v)).collect())
            }
            "inactive" => Search::Number("inactive", tokens.map(|v| mysql_number(&v)).collect()),
            _ => return None,
        });
    }
    Some(out)
}

/// The parameters as the links write them.
pub(crate) fn linked(parameters: &Parameters) -> Vec<(String, String)> {
    parameters
        .iter()
        .flat_map(|(name, is_array, values)| {
            values.iter().map(move |(key, value)| {
                let name = if *is_array {
                    format!("{name}[{key}]")
                } else {
                    name.clone()
                };
                (name, value.clone())
            })
        })
        .collect()
}

/// `GET /api/insurance_company` (`AP6.87`): `base` is the site address
/// and the request's path.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    base: &str,
    raw_query: Option<&str>,
) -> Result<Response, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::InsuranceCompanies).await?;
    let parameters = parameters(raw_query);
    let Some(searches) = searches(&parameters) else {
        return Ok(refused(
            json!({"search": ["invalid or unsupported search parameter"]}),
        ));
    };
    let data: Vec<Value> = companies::search(conn, &searches)
        .await?
        .into_iter()
        .map(Value::Object)
        .collect();
    Ok(processing(
        StatusCode::OK,
        json!([]),
        Value::Array(data),
        paged_links(base, &linked(&parameters), (0, 0, false)),
    ))
}

/// The number a text id names, when it names a whole one.
fn whole_id(text: &str) -> Option<String> {
    let number = mysql_number(text);
    (number.fract() == 0.0).then(|| format!("{number:.0}"))
}

/// The company `iid` names, every column of it.
async fn company(conn: &mut PgConnection, iid: &str) -> Result<Option<Fields>, openemr_db::Error> {
    let Some(id) = whole_id(iid) else {
        return Ok(None);
    };
    let filter = Filter {
        equal: vec![("id", id)],
        uuid: None,
    };
    let rows = records::rows(conn, Table::InsuranceCompanies, &filter).await?;
    Ok(rows.into_iter().next())
}

/// `GET /api/insurance_company/:iid` (`AP6.88`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn one(conn: &mut PgConnection, iid: &str) -> Result<Response, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::InsuranceCompanies).await?;
    Ok(company(conn, iid)
        .await?
        .map_or_else(nothing, |row| Json(row).into_response()))
}

/// `GET /api/insurance_type` (`AP6.89`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn types(conn: &mut PgConnection) -> Result<Response, openemr_db::Error> {
    let names = companies::types(conn).await?;
    if names.is_empty() {
        return Ok(nothing());
    }
    let numbered: Fields = (1..)
        .zip(names)
        .map(|(n, name): (u32, _)| (n.to_string(), Value::String(name)))
        .collect();
    Ok(Json(numbered).into_response())
}

fn refused(messages: Value) -> Response {
    processing(StatusCode::BAD_REQUEST, messages, json!([]), json!([]))
}

/// The company's rules (`InsuranceCompanyValidator`, insert context).
fn company_rules() -> Vec<Chain> {
    use Rule::{IsString, LengthBetween, Numeric};
    let text = |key, max| Chain::optional(key, vec![IsString, LengthBetween(1, max)]);
    vec![
        Chain::required("name", vec![LengthBetween(2, 255)]),
        Chain::optional("attn", vec![LengthBetween(2, 255)]),
        Chain::optional("cms_id", vec![LengthBetween(2, 15)]),
        Chain::optional("alt_cms_id", vec![LengthBetween(2, 15)]),
        Chain::optional("ins_type_code", vec![Numeric]),
        Chain::optional("x12_receiver_id", vec![LengthBetween(2, 25)]),
        Chain::optional("x12_default_partner_id", vec![Numeric]),
        text("line1", 255),
        text("line2", 255),
        text("city", 255),
        text("state", 35),
        text("zip", 10),
        text("country", 255),
    ]
}

/// `AddressData::fromArray`: members that are not text are empty.
fn address_of(fields: &Fields) -> Address {
    let text = |key: &str| fields.get(key).and_then(Value::as_str).map(str::to_owned);
    Address {
        parts: std::array::from_fn(|n| text(ADDRESS[n]).unwrap_or_default()),
        plus_four: text("plus_four"),
    }
}

/// The refusal of a write's fields, if any: the company's rules, then the
/// address's (`AddressService::validate`).
fn invalid(fields: &Fields) -> Option<Response> {
    let Ok(company) = validate(&company_rules(), fields) else {
        return Some(server_error());
    };
    if !company.is_empty() {
        return Some(refused(Value::Object(company)));
    }
    let address = address_of(fields);
    let mut checked: Fields = ADDRESS
        .iter()
        .zip(&address.parts)
        .map(|(key, part)| ((*key).to_owned(), json!(part)))
        .collect();
    checked.insert("plus_four".to_owned(), json!(address.plus_four));
    let rules: Vec<Chain> = ADDRESS
        .iter()
        .zip([255, 255, 255, 35, 10, 255, 4])
        .map(|(key, max)| Chain::optional(key, vec![Rule::LengthBetween(2, max)]))
        .collect();
    match validate(&rules, &checked) {
        Ok(messages) if messages.is_empty() => None,
        Ok(messages) => Some(refused(Value::Object(messages))),
        Err(_) => Some(server_error()),
    }
}

/// A column's value as the write binds it: `cqm_sop`, which no rule
/// checks, is read as MySQL reads a number.
fn bound(column: &str, value: Option<&Value>) -> Option<String> {
    let text = value.and_then(php_string)?;
    Some(match column {
        "cqm_sop" => format!("{:.0}", mysql_number(&text)),
        _ => text,
    })
}

/// The telephone number a body gives, split as `getPhoneParts` splits it:
/// the first three, three and four digits with anything but digits
/// between; all empty when there are none.
fn phone_parts(text: &str) -> [String; 3] {
    let bytes = text.as_bytes();
    let from = |start: usize| -> Option<[String; 3]> {
        let mut at = start;
        let mut parts: [String; 3] = Default::default();
        for (n, length) in [3, 3, 4].into_iter().enumerate() {
            while n > 0 && bytes.get(at).is_some_and(|b| !b.is_ascii_digit()) {
                at += 1;
            }
            let digits = bytes.get(at..at + length)?;
            if !digits.iter().all(u8::is_ascii_digit) {
                return None;
            }
            parts[n] = String::from_utf8_lossy(digits).into_owned();
            at += length;
        }
        Some(parts)
    };
    (0..bytes.len()).find_map(from).unwrap_or_default()
}

/// The telephone number a write is to store, if it gives one.
fn phone(fields: &Fields) -> Option<[String; 3]> {
    let text = fields.get("phone").and_then(php_string)?;
    (!text.is_empty()).then(|| phone_parts(&text))
}

/// `POST /api/insurance_company` (`AP6.90`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn create(conn: &mut PgConnection, body: &[u8]) -> Result<Response, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::InsuranceCompanies).await?;
    let fields = body_fields(body);
    if let Some(refusal) = invalid(&fields) {
        return Ok(refusal);
    }
    let id = openemr_db::encounters::next_number(conn).await?;
    let mut values = vec![("id", Some(id.to_string()))];
    for column in COLUMNS {
        let value = bound(column, fields.get(column));
        let value = match column {
            "x12_default_partner_id" => Some(value.unwrap_or_default()),
            _ => value,
        };
        values.push((column, value));
    }
    let inactive = fields.get("inactive").and_then(php_string);
    let inactive = inactive.map_or(0.0, |text| mysql_number(&text));
    values.push(("inactive", Some(format!("{inactive:.0}"))));
    records::insert(conn, Table::InsuranceCompanies, &values).await?;
    let given = |key: &str| {
        fields
            .get(key)
            .is_some_and(|v| !v.is_null() && v.as_str() != Some(""))
    };
    if given("city") && given("state") {
        companies::insert_address(conn, id, &address_of(&fields)).await?;
    }
    if let Some(parts) = phone(&fields) {
        companies::insert_work_phone(conn, id, &parts).await?;
    }
    Ok((StatusCode::CREATED, Json(json!({ "iid": id }))).into_response())
}

/// The address a `PUT` stores: what is stored, replaced member by member
/// with what is given.
async fn merged_address(
    conn: &mut PgConnection,
    id: i64,
    fields: &Fields,
) -> Result<Address, openemr_db::Error> {
    let mut merged = Fields::new();
    if let Some(stored) = companies::address(conn, id).await? {
        for (key, part) in ADDRESS.iter().zip(stored.parts) {
            merged.insert((*key).to_owned(), Value::String(part));
        }
        merged.insert("plus_four".to_owned(), json!(stored.plus_four));
    }
    for key in ADDRESS {
        if let Some(value) = fields.get(key) {
            merged.insert(key.to_owned(), value.clone());
        }
    }
    Ok(address_of(&merged))
}

/// `PUT /api/insurance_company/:iid` (`AP6.91`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn update(
    conn: &mut PgConnection,
    iid: &str,
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::InsuranceCompanies).await?;
    let fields = body_fields(body);
    if let Some(refusal) = invalid(&fields) {
        return Ok(refusal);
    }
    let Some(existing) = company(conn, iid).await? else {
        return Ok(nothing());
    };
    let Some(id) = existing.get("id").and_then(Value::as_i64) else {
        return Ok(nothing());
    };
    let values: Vec<(&'static str, Option<String>)> = COLUMNS
        .iter()
        .map(|&column| {
            let value = fields.get(column).or_else(|| existing.get(column));
            (column, bound(column, value))
        })
        .collect();
    companies::update(conn, id, &values).await?;
    if ADDRESS.iter().any(|key| fields.contains_key(*key)) {
        if !is_numeric(iid) {
            return Ok(crate::work::kept(nothing()));
        }
        let address = merged_address(conn, id, &fields).await?;
        if !companies::update_addresses(conn, id, &address).await? {
            companies::insert_address(conn, id, &address).await?;
        }
    }
    if let Some(parts) = phone(&fields)
        && !companies::update_work_phone(conn, id, &parts).await?
    {
        // OpenEMR stores the number and then answers as if it had failed.
        companies::insert_work_phone(conn, id, &parts).await?;
        return Ok(crate::work::kept(nothing()));
    }
    Ok(Json(json!({ "iid": iid })).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_telephone_number_is_split_where_its_digits_are() {
        let parts = |text| phone_parts(text).join("/");
        assert_eq!(parts("(555) 123-4567"), "555/123/4567");
        assert_eq!(parts("ext 1 5551234567 x2"), "555/123/4567");
        assert_eq!(parts("12345"), "//");
    }

    #[test]
    fn an_array_parameter_keeps_its_keys_for_the_links() {
        let read = parameters(Some("name%5B%5D=a&name%5B%5D=b&inactive=0&inactive=1"));
        assert_eq!(
            linked(&read),
            [
                ("name[0]".to_owned(), "a".to_owned()),
                ("name[1]".to_owned(), "b".to_owned()),
                ("inactive".to_owned(), "1".to_owned()),
            ]
        );
    }
}
