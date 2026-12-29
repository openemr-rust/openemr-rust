//! The lines of care plan forms as OpenEMR's `CarePlanService::search` reads
//! them (`src/Services/CarePlanService.php`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::{Bind, objects};

const SELECT: &str = "SELECT p.uuid::text AS puuid, e.uuid::text AS euuid, e.sensitivity, \
    f.form_id::text AS form_id, \
    CASE WHEN f.date <= TIMESTAMP '2022-04-09' THEN '_' ELSE '-SK-' END AS separator, \
    to_char(f.date, 'YYYY-MM-DD HH24:MI:SS') AS creation_date, c.code, c.codetext, \
    c.description, c.plan_status, to_char(c.date, 'YYYY-MM-DD HH24:MI:SS') AS \"date\", \
    to_char(c.date_end, 'YYYY-MM-DD HH24:MI:SS') AS date_end, \
    CASE WHEN u.npi <> '' THEN u.uuid::text END AS provider_uuid, \
    u.uuid::text AS author_uuid, m.notes AS mood, c.reason_code, c.reason_description, \
    to_char(c.proposed_date, 'YYYY-MM-DD HH24:MI:SS') AS proposed_date \
  FROM forms f \
  JOIN form_care_plan c ON c.id = f.form_id AND c.pid = f.pid \
    AND c.encounter = f.encounter::text \
  JOIN form_encounter e ON e.encounter = f.encounter AND e.pid = f.pid \
  JOIN patient_data p ON p.pid = f.pid \
  LEFT JOIN users u ON u.username = c.\"user\" COLLATE openemr_ci AND u.username <> '' \
  LEFT JOIN list_options m ON m.list_id COLLATE openemr_ci = 'Plan_of_Care_Type' \
    AND m.option_id = c.care_plan_type COLLATE openemr_ci \
  WHERE f.formdir COLLATE openemr_ci = 'care_plan' AND f.deleted = 0 AND e.uuid IS NOT NULL";

/// A care plan form: its encounter's uuid and its number.
pub type Form = (Uuid, String);

/// The lines of type `kind`, a form's together, newest encounter first: of
/// forms in every set of `forms`, and of patients in every set of
/// `patients`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn lines(
    conn: &mut PgConnection,
    kind: &'static str,
    forms: &[Vec<Form>],
    patients: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = vec![Bind::Text(kind.to_owned())];
    let mut query = format!("{SELECT} AND c.care_plan_type COLLATE openemr_ci = $1");
    for set in forms {
        let mut any = vec!["FALSE".to_owned()];
        for (encounter, form) in set {
            binds.push(Bind::Uuid(*encounter));
            binds.push(Bind::Text(form.clone()));
            let n = binds.len();
            any.push(format!("(e.uuid = ${} AND f.form_id::text = ${n})", n - 1));
        }
        query.push_str(" AND (");
        query.push_str(&any.join(" OR "));
        query.push(')');
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    // A form's lines have no key of their own: they keep their stored order.
    query.push_str(" ORDER BY e.encounter DESC, f.date DESC, f.form_id, c.ctid");
    objects(conn, query, binds).await
}
