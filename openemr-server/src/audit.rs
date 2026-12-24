//! The tamper report (`AU5.14`), as `audit_log_tamper_report.php` serves
//! it.

use axa::AppContext;
use axa::error::{Error, ErrorDetail, Result};
use axa::routes::Routes;
use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use openemr_db::audit::{Filters, SortBy, Tampered, tamper_report_filtered};
use serde::{Deserialize, Serialize};

use crate::auth::{SignedIn, permit};

/// The audit routes.
pub fn routes() -> Routes {
    Routes::new().prefix("/audit").add("/tamper", get(tamper))
}

/// The page's form, by OpenEMR's names.
#[derive(Debug, Default, Deserialize)]
pub struct TamperQuery {
    /// `start_date`: `YYYY-MM-DD HH:MM:SS`; today's start when absent.
    pub start_date: Option<String>,
    /// `end_date`: likewise; today's end when absent.
    pub end_date: Option<String>,
    /// `form_user`.
    pub form_user: Option<String>,
    /// `form_pid`.
    pub form_pid: Option<String>,
    /// `eventname`.
    pub eventname: Option<String>,
    /// `sortby`.
    pub sortby: Option<String>,
}

/// The report: the range it covers, then its lines.
#[derive(Debug, Serialize)]
pub struct TamperReport {
    /// The start, as used.
    pub start_date: String,
    /// The end, as used.
    pub end_date: String,
    /// The lines, as `AU5.8` finds them.
    pub lines: Vec<Tampered>,
    /// Whether every entry in the range was checked.
    pub complete: bool,
}

fn bad(code: &str, title: &str) -> Error {
    Error::CustomError(StatusCode::BAD_REQUEST, ErrorDetail::new(code, title))
}

/// `YYYY-MM-DD HH:MM:SS`, each field in range.
fn is_timestamp(s: &str) -> bool {
    let b = s.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    let num = |r: std::ops::Range<usize>| s[r].parse::<u32>().unwrap_or(99);
    b.len() == 19
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b' '
        && b[13] == b':'
        && b[16] == b':'
        && [0..4, 5..7, 8..10, 11..13, 14..16, 17..19]
            .into_iter()
            .all(digits)
        && (1..=12).contains(&num(5..7))
        && (1..=31).contains(&num(8..10))
        && num(11..13) < 24
        && num(14..16) < 60
        && num(17..19) < 60
}

/// `GET /audit/tamper` (`AU5.14`): for `admin`/`super` only.
async fn tamper(
    State(ctx): State<AppContext>,
    user: SignedIn,
    Query(query): Query<TamperQuery>,
) -> Result<Json<TamperReport>> {
    permit(&ctx, &user, "admin", "super", &[]).await?;
    let mut conn = ctx.db.acquire().await?;
    let today = sqlx::query_scalar::<_, String>("SELECT to_char(LOCALTIMESTAMP, 'YYYY-MM-DD')")
        .fetch_one(&mut *conn)
        .await?;
    let given = |v: Option<String>| v.filter(|v| !v.is_empty());
    let start = given(query.start_date).unwrap_or_else(|| format!("{today} 00:00:00"));
    let end = given(query.end_date).unwrap_or_else(|| format!("{today} 23:59:59"));
    if !is_timestamp(&start) || !is_timestamp(&end) {
        return Err(bad("bad_date", "Dates are YYYY-MM-DD HH:MM:SS"));
    }
    if start > end {
        return Err(bad(
            "start_after_end",
            "Start Date should not be greater than End Date",
        ));
    }
    let sort_by = match given(query.sortby) {
        None => None,
        Some(name) => Some(SortBy::parse(&name).ok_or_else(|| bad("bad_sort", "Unknown sort"))?),
    };
    let filters = Filters {
        user: query.form_user,
        patient: query.form_pid,
        event: query.eventname,
        sort_by,
    };
    let report = tamper_report_filtered(&mut conn, &start, &end, &filters)
        .await
        .map_err(Error::wrap)?;
    Ok(Json(TamperReport {
        start_date: start,
        end_date: end,
        lines: report.lines,
        complete: report.complete,
    }))
}

#[cfg(test)]
mod tests {
    use super::is_timestamp;

    #[test]
    fn timestamps_are_checked() {
        assert!(is_timestamp("2026-12-06 00:00:00"));
        assert!(is_timestamp("2026-12-31 23:59:59"));
        for bad in [
            "2026-12-06",
            "2026-13-01 00:00:00",
            "2026-12-06 24:00:00",
            "2026-12-06T00:00:00",
            "2026-12-06 00:00:0x",
            "２026-12-06 00:00:00",
        ] {
            assert!(!is_timestamp(bad), "{bad}");
        }
    }
}
