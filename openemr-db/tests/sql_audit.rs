//! `auditSQLEvent` (`AU5.10`–`AU5.12`) against OpenEMR 8.6.0's own
//! `EventAuditLogger`, run by PHP 8.6 over the same cases
//! (`fixtures/sql-audit-golden.php`, `sql-audit-cases.json`,
//! `sql-audit-golden.json`, made 2026-12-06), and one live write.

use openemr_db::sql_audit::{Actor, AuditConfig, Bind, Category, audit_sql_event, classify};
use serde_json::Value;

fn category(value: &str) -> Category {
    [
        Category::PatientRecord,
        Category::Scheduling,
        Category::Order,
        Category::LabOrder,
        Category::LabResult,
        Category::SecurityAdministration,
        Category::Other,
    ]
    .into_iter()
    .find(|c| c.value() == value)
    .expect("category")
}

fn bind(value: &Value) -> Bind {
    match value {
        Value::Null => Bind::Null,
        Value::Bool(b) => Bind::Bool(*b),
        Value::Number(n) => n
            .as_i64()
            .map_or_else(|| Bind::Float(n.as_f64().expect("float")), Bind::Int),
        Value::String(s) => Bind::Text(s.clone()),
        other => panic!("bind {other}"),
    }
}

/// The session's `pid` as OpenEMR reads it: a positive integer, or a
/// string of digits.
fn session_pid(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_i64().filter(|&p| p > 0),
        Value::String(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => {
            s.parse().ok()
        }
        _ => None,
    }
}

#[test]
fn statements_are_judged_as_openemr_judges_them() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/sql-audit-cases.json")).expect("cases");
    let golden: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/sql-audit-golden.json")).expect("golden");
    assert_eq!(cases.len(), golden.len());
    for (case, expected) in cases.iter().zip(&golden) {
        let statement = case["statement"].as_str().expect("statement");
        let c = &case["config"];
        let config = AuditConfig {
            enabled: c["enabled"].as_bool().expect("enabled"),
            force_breakglass: c["force_breakglass"].as_bool().expect("force"),
            query_events: c["query_events"].as_bool().expect("query"),
            http_request_events: false,
            categories: c["categories"]
                .as_array()
                .expect("categories")
                .iter()
                .map(|v| category(v.as_str().expect("value")))
                .collect(),
        };
        let user = case["user"].as_str().expect("user");
        let breakglass = c["breakglass_users"]
            .as_array()
            .expect("users")
            .iter()
            .any(|u| u == user);
        let binds: Vec<Bind> = case["binds"]
            .as_array()
            .map_or_else(Vec::new, |b| b.iter().map(bind).collect());
        let got = classify(statement, &binds)
            .filter(|c| config.should_log(c, breakglass && config.force_breakglass));
        match (got, expected) {
            (None, Value::Null) => {}
            (Some(got), Value::Object(e)) => {
                assert_eq!(got.event(), e["event"], "{statement}");
                assert_eq!(got.label, e["category"], "{statement}");
                assert_eq!(got.comments, e["comments"], "{statement}");
                let pid = if got.category == Category::PatientRecord {
                    session_pid(&case["session_pid"]).unwrap_or(0)
                } else {
                    0
                };
                assert_eq!(pid, e["patient_id"].as_i64().expect("pid"), "{statement}");
                let outcome = case["outcome"].as_bool().expect("outcome");
                assert_eq!(
                    i64::from(outcome),
                    e["success"].as_i64().expect("success"),
                    "{statement}"
                );
            }
            (got, expected) => panic!("{statement}: {got:?} but OpenEMR {expected}"),
        }
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_logged_statement_is_one_log_row() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = sqlx::PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    let mut tx = pool.begin().await.expect("begin");
    sqlx::raw_sql(
        "DELETE FROM globals WHERE gl_name IN ('enable_auditlog', 'audit_events_query', 'audit_events_patient-record', 'audit_events_lab-order', 'gbl_force_log_breakglass');
         INSERT INTO gacl_aro (id, section_value, value, order_value, name, hidden) VALUES (9510, 'users', 'au510_bree', 10, 'Bree', 0);
         INSERT INTO gacl_groups_aro_map (group_id, aro_id) SELECT id, 9510 FROM gacl_aro_groups WHERE value = 'breakglass';",
    )
    .execute(&mut *tx)
    .await
    .expect("fixture");
    let config = AuditConfig::load(&mut tx).await.expect("config");
    assert!(config.enabled && config.force_breakglass && !config.query_events);
    assert!(
        !config.categories.contains(&Category::LabOrder),
        "no default in globals.inc.php"
    );
    assert_eq!(config.categories.len(), 6);

    let actor = Actor {
        user: "au510_cole",
        group: "Default",
        patient: Some(42),
    };
    let id = audit_sql_event(
        &mut tx,
        &config,
        &actor,
        "UPDATE patient_data SET fname = ? WHERE pid = ?",
        true,
        &[Bind::Text("Ann".into()), Bind::Int(42)],
    )
    .await
    .expect("audit")
    .expect("logged");
    let row: (String, String, String, i64, i16) = sqlx::query_as(
        "SELECT event, category, convert_from(decode(comments, 'base64'), 'UTF8'), patient_id, success FROM log WHERE id = $1",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await
    .expect("row");
    assert_eq!(
        row,
        (
            "patient-record-update".to_owned(),
            "Patient Demographics".to_owned(),
            "UPDATE patient_data SET fname = ? WHERE pid = ? ('Ann','42')".to_owned(),
            42,
            1
        )
    );
    // A select is not logged by default, unless the user is breakglass.
    let select = "SELECT * FROM patient_data WHERE pid = 42";
    assert_eq!(
        audit_sql_event(&mut tx, &config, &actor, select, true, &[])
            .await
            .expect("audit"),
        None
    );
    let bree = Actor {
        user: "au510_bree",
        ..actor
    };
    assert!(
        audit_sql_event(&mut tx, &config, &bree, select, true, &[])
            .await
            .expect("audit")
            .is_some()
    );
    tx.rollback().await.expect("rollback");
}
