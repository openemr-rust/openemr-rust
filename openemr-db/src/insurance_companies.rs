//! Insurance companies, their addresses and telephone numbers, as
//! OpenEMR's `InsuranceCompanyService`, `AddressService` and
//! `PhoneNumberService` read and write them (`src/Services/`,
//! `AP6.87`–`AP6.91`).

use serde_json::{Map, Value};
use sqlx::{AssertSqlSafe, PgConnection};
use uuid::Uuid;

use crate::Error;
use crate::records::{Bind, Numbered, Table, objects, stored, take_turn};

const SELECT: &str = "SELECT i.id, i.uuid::text AS uuid, i.name, i.attn, i.cms_id, \
       i.ins_type_code, i.x12_receiver_id, i.x12_default_partner_id, \
       x.name AS x12_default_partner_name, i.alt_cms_id, i.inactive, \
       w.id AS work_id, f.id AS fax_id, \
       CASE WHEN w.id IS NOT NULL THEN concat(coalesce(w.country_code::text, ''), \
            coalesce(w.area_code::text, ''), coalesce(w.prefix::text, ''), w.number::text) \
       END AS work_number, \
       CASE WHEN f.id IS NOT NULL THEN concat(coalesce(f.country_code::text, ''), \
            coalesce(f.area_code::text, ''), coalesce(f.prefix::text, ''), f.number::text) \
       END AS fax_number, \
       a.line1, a.line2, a.city, a.state, a.zip, a.plus_four, a.country, \
       to_char(i.date_created, 'YYYY-MM-DD HH24:MI:SS') AS date_created, \
       to_char(i.last_updated, 'YYYY-MM-DD HH24:MI:SS') AS last_updated \
     FROM insurance_companies i \
     LEFT JOIN addresses a ON i.id = a.foreign_id \
     LEFT JOIN phone_numbers w ON i.id = w.foreign_id AND w.number IS NOT NULL AND w.type = 2 \
     LEFT JOIN phone_numbers f ON i.id = f.foreign_id AND f.number IS NOT NULL AND f.type = 5 \
     LEFT JOIN x12_partners x ON i.x12_default_partner_id = x.id";

/// One search parameter's values, any of which may match.
#[derive(Debug, Clone, PartialEq)]
pub enum Search {
    /// `uuid`.
    Uuids(Vec<Uuid>),
    /// Part of the name, whatever its case.
    Name(Vec<String>),
    /// A column equal to the text, case and all. The column MUST be the
    /// caller's constant.
    Exact(&'static str, Vec<String>),
    /// A column equal to the number. The column MUST be the caller's
    /// constant.
    Number(&'static str, Vec<f64>),
}

/// The condition one value makes, numbered `$n`, and its bind.
fn alternatives(search: &Search, binds: &mut Vec<Bind>) -> Vec<String> {
    let mut one = |bind: Bind, condition: &dyn Fn(usize) -> String| {
        binds.push(bind);
        condition(binds.len())
    };
    match search {
        Search::Uuids(values) => values
            .iter()
            .map(|v| one(Bind::Uuid(*v), &|n| format!("i.uuid = ${n}")))
            .collect(),
        Search::Name(values) => values
            .iter()
            .map(|v| {
                one(Bind::Text(format!("%{v}%")), &|n| {
                    format!("i.name COLLATE openemr_ci LIKE ${n}")
                })
            })
            .collect(),
        Search::Exact(column, values) => values
            .iter()
            .map(|v| {
                one(Bind::Text(v.clone()), &|n| {
                    format!("i.{column} COLLATE \"C\" = ${n}")
                })
            })
            .collect(),
        Search::Number(column, values) => values
            .iter()
            .map(|v| one(Bind::Float(*v), &|n| format!("i.{column} = ${n}")))
            .collect(),
    }
}

/// The companies every one of `searches` selects, one row for each address
/// and telephone number pairing.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn search(
    conn: &mut PgConnection,
    searches: &[Search],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let conditions: Vec<String> = searches
        .iter()
        .map(|s| format!("({})", alternatives(s, &mut binds).join(" OR ")))
        .collect();
    let mut query = SELECT.to_owned();
    if !conditions.is_empty() {
        query = format!("{query} WHERE {}", conditions.join(" AND "));
    }
    query.push_str(" ORDER BY i.id, a.id, w.id, f.id");
    objects(conn, query, binds).await
}

/// The insurance type names, by code.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn types(conn: &mut PgConnection) -> Result<Vec<String>, Error> {
    Ok(
        sqlx::query_scalar("SELECT type::text FROM insurance_type_codes ORDER BY id")
            .fetch_all(conn)
            .await?,
    )
}

/// Set `values` (each column a constant of the caller's) on the company
/// `id`, converted as MySQL's non-strict mode does.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn update(
    conn: &mut PgConnection,
    id: i64,
    values: &[(&'static str, Option<String>)],
) -> Result<(), Error> {
    let mut sets = Vec::new();
    for (index, (column, _)) in values.iter().enumerate() {
        let value = stored(conn, Table::InsuranceCompanies, column, index + 1).await?;
        sets.push(format!("{column} = {value}"));
    }
    // Safe: the columns are constants; values are bound.
    let sql = format!(
        "UPDATE insurance_companies SET {} WHERE id = ${}",
        sets.join(", "),
        values.len() + 1
    );
    let mut query = sqlx::query(AssertSqlSafe(sql));
    for (_, value) in values {
        query = query.bind(value.clone());
    }
    query.bind(id).execute(conn).await?;
    Ok(())
}

/// An address as OpenEMR's `AddressData`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Address {
    /// `line1`, `line2`, `city`, `state`, `zip` and `country`.
    pub parts: [String; 6],
    /// `plus_four`.
    pub plus_four: Option<String>,
}

/// The first address of `foreign_id`, its null columns empty.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn address(conn: &mut PgConnection, foreign_id: i64) -> Result<Option<Address>, Error> {
    let found: Option<(Vec<String>, Option<String>)> = sqlx::query_as(
        "SELECT ARRAY[coalesce(line1, ''), coalesce(line2, ''), coalesce(city, ''), \
                coalesce(state, ''), coalesce(zip, ''), coalesce(country, '')]::text[], \
                plus_four::text \
           FROM addresses WHERE foreign_id = $1 ORDER BY id LIMIT 1",
    )
    .bind(foreign_id)
    .fetch_optional(conn)
    .await?;
    Ok(found.map(|(parts, plus_four)| Address {
        parts: parts.try_into().unwrap_or_default(),
        plus_four,
    }))
}

/// Set every address of `foreign_id` to `address`; whether there was one.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn update_addresses(
    conn: &mut PgConnection,
    foreign_id: i64,
    address: &Address,
) -> Result<bool, Error> {
    let [line1, line2, city, state, zip, country] = &address.parts;
    let done = sqlx::query(
        "UPDATE addresses SET line1 = $1::text::varchar(255), line2 = $2::text::varchar(255), \
                city = $3::text::varchar(255), state = $4::text::varchar(35), \
                zip = $5::text::varchar(10), plus_four = $6::text::varchar(4), \
                country = $7::text::varchar(255) WHERE foreign_id = $8",
    )
    .bind(line1)
    .bind(line2)
    .bind(city)
    .bind(state)
    .bind(zip)
    .bind(&address.plus_four)
    .bind(country)
    .bind(foreign_id)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Add `address` for `foreign_id`, numbered after the largest id.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn insert_address(
    conn: &mut PgConnection,
    foreign_id: i64,
    address: &Address,
) -> Result<(), Error> {
    let [line1, line2, city, state, zip, country] = &address.parts;
    take_turn(conn, Numbered::Addresses).await?;
    sqlx::query(
        "INSERT INTO addresses \
           (id, line1, line2, city, state, zip, plus_four, country, foreign_id) \
         SELECT coalesce(max(id), 0) + 1, $1::text::varchar(255), $2::text::varchar(255), \
                $3::text::varchar(255), $4::text::varchar(35), $5::text::varchar(10), \
                $6::text::varchar(4), $7::text::varchar(255), $8 FROM addresses",
    )
    .bind(line1)
    .bind(line2)
    .bind(city)
    .bind(state)
    .bind(zip)
    .bind(&address.plus_four)
    .bind(country)
    .bind(foreign_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Add the work number `parts` (area code, prefix and number) for
/// `foreign_id`, with country code `+1`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn insert_work_phone(
    conn: &mut PgConnection,
    foreign_id: i64,
    [area, prefix, number]: &[String; 3],
) -> Result<(), Error> {
    take_turn(conn, Numbered::PhoneNumbers).await?;
    sqlx::query(
        "INSERT INTO phone_numbers \
           (id, country_code, area_code, prefix, number, type, foreign_id) \
         SELECT coalesce(max(id), 0) + 1, '+1', $1, $2, $3, 2, $4 FROM phone_numbers",
    )
    .bind(area)
    .bind(prefix)
    .bind(number)
    .bind(foreign_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Set the work numbers of `foreign_id` to `parts`; whether it has a
/// telephone number of any type.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn update_work_phone(
    conn: &mut PgConnection,
    foreign_id: i64,
    [area, prefix, number]: &[String; 3],
) -> Result<bool, Error> {
    sqlx::query(
        "UPDATE phone_numbers SET country_code = '+1', area_code = $1, prefix = $2, number = $3 \
          WHERE foreign_id = $4 AND type = 2",
    )
    .bind(area)
    .bind(prefix)
    .bind(number)
    .bind(foreign_id)
    .execute(&mut *conn)
    .await?;
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM phone_numbers WHERE foreign_id = $1)")
            .bind(foreign_id)
            .fetch_one(conn)
            .await?,
    )
}
