//! Code descriptions as OpenEMR's `lookup_code_descriptions` finds them
//! (`custom/code_types.inc.php`).

use sqlx::{AssertSqlSafe, PgConnection};

use crate::Error;

/// Where an external code set keeps its codes (`define_external_table`):
/// table, code column, description, short description, conditions, order.
struct External {
    table: &'static str,
    code: &'static str,
    description: &'static str,
    short: &'static str,
    conditions: &'static str,
    order: &'static str,
}

/// The external code sets by `code_types.ct_external`. The SNOMED sets
/// (2, 7, 9–12) read tables the importer makes, and are looked up only
/// when they exist.
const fn external(id: i64) -> Option<External> {
    let (table, code, description, short, conditions, order) = match id {
        0 => ("codes", "code", "code_text", "code_text_short", "", "id"),
        4 => (
            "icd9_dx_code",
            "formatted_dx_code",
            "long_desc",
            "short_desc",
            " AND t.active = 1",
            "revision DESC",
        ),
        5 => (
            "icd9_sg_code",
            "formatted_sg_code",
            "long_desc",
            "short_desc",
            " AND t.active = 1",
            "revision DESC",
        ),
        7 => (
            "sct_descriptions",
            "conceptid",
            "term",
            "term",
            " AND t.descriptionstatus = 0 AND t.descriptiontype = 3",
            "",
        ),
        2 | 9 => (
            "sct_descriptions",
            "conceptid",
            "term",
            "term",
            " AND t.descriptionstatus = 0 AND t.descriptiontype = 1",
            "",
        ),
        10..=12 => (
            "sct2_description",
            "conceptid",
            "term",
            "term",
            " AND t.active = 1",
            "",
        ),
        1 => (
            "icd10_dx_order_code",
            "formatted_dx_code",
            "long_desc",
            "short_desc",
            " AND t.active = 1 AND t.valid_for_coding = '1'",
            "revision DESC",
        ),
        6 => (
            "icd10_pcs_order_code",
            "pcs_code",
            "long_desc",
            "short_desc",
            " AND t.active = 1 AND t.valid_for_coding = '1'",
            "revision DESC",
        ),
        13 => ("valueset", "code", "description", "description", "", ""),
        14 => ("valueset_oid", "code", "description", "description", "", ""),
        _ => return None,
    };
    Some(External {
        table,
        code,
        description,
        short,
        conditions,
        order,
    })
}

/// The join a SNOMED set needs with `sct_concepts`, by `ct_external`.
const fn snomed_join(id: i64) -> &'static str {
    match id {
        2 => {
            " INNER JOIN sct_concepts c ON t.conceptid = c.conceptid \
              AND c.fullyspecifiedname COLLATE openemr_ci LIKE '%(disorder)'"
        }
        9 => {
            " INNER JOIN sct_concepts c ON t.conceptid = c.conceptid \
              AND c.fullyspecifiedname COLLATE openemr_ci LIKE '%(procedure)'"
        }
        10 => " AND t.term COLLATE openemr_ci LIKE '%(disorder)'",
        12 => " AND t.term COLLATE openemr_ci LIKE '%(procedure)'",
        _ => "",
    }
}

/// One code's description (`TYPE:CODE[:MODIFIER]`), long or `short`,
/// when its type is an active code type whose set has the code.
async fn description(
    conn: &mut PgConnection,
    codestring: &str,
    short: bool,
) -> Result<Option<String>, Error> {
    let mut parts = codestring.split(':');
    let kind = parts.next().unwrap_or_default();
    let code = parts.next();
    let modifier = parts.next().filter(|m| !m.is_empty() && *m != "0");
    let row: Option<(i32, i16)> = sqlx::query_as(
        "SELECT ct_id, ct_external FROM code_types WHERE ct_active = 1 AND ct_key = $1 \
          ORDER BY ct_seq, ct_key LIMIT 1",
    )
    .bind(kind)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((ct_id, ct_external)) = row else {
        return Ok(None);
    };
    let id = i64::from(ct_external);
    let Some(set) = external(id) else {
        return Ok(None);
    };
    if !table_exists(conn, set.table).await?
        || (matches!(id, 2 | 9) && !table_exists(conn, "sct_concepts").await?)
    {
        return Ok(None);
    }
    let column = if short { set.short } else { set.description };
    let join = if matches!(id, 2 | 9) {
        snomed_join(id)
    } else {
        ""
    };
    let filter = if matches!(id, 10 | 12) {
        snomed_join(id)
    } else {
        ""
    };
    let kind_filter = if id == 0 {
        format!(" AND t.code_type = {ct_id}")
    } else {
        String::new()
    };
    let modifier_filter = if modifier.is_some() {
        " AND t.modifier = $2 COLLATE openemr_ci"
    } else {
        ""
    };
    let order = if set.order.is_empty() {
        String::new()
    } else {
        format!(" ORDER BY t.{}", set.order)
    };
    // Safe: tables, columns and conditions are constants; codes are bound.
    let sql = format!(
        "SELECT t.{column}::text FROM {} t{join} WHERE t.{}::text = $1 COLLATE openemr_ci\
         {kind_filter}{modifier_filter}{}{filter}{order} LIMIT 1",
        set.table, set.code, set.conditions,
    );
    let mut query = sqlx::query_scalar::<_, Option<String>>(AssertSqlSafe(sql)).bind(code);
    if let Some(modifier) = modifier {
        query = query.bind(modifier);
    }
    Ok(query.fetch_optional(&mut *conn).await?.flatten())
}

/// Whether the table `name` exists.
async fn table_exists(conn: &mut PgConnection, name: &str) -> Result<bool, Error> {
    Ok(sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL")
        .bind(name)
        .fetch_one(&mut *conn)
        .await?)
}

/// `lookup_code_descriptions`: the descriptions of `codes` (`;`
/// separated) found and not empty, joined with `; `.
async fn descriptions(conn: &mut PgConnection, codes: &str, short: bool) -> Result<String, Error> {
    let mut text = String::new();
    for codestring in codes.split(';').filter(|c| !c.is_empty()) {
        if let Some(found) = description(conn, codestring, short).await?
            && !found.is_empty()
            && found != "0"
        {
            if !text.is_empty() {
                text.push_str("; ");
            }
            text.push_str(&found);
        }
    }
    Ok(text)
}

/// `CodeTypesService::lookup_code_description`: the long descriptions
/// of `codes`, or else the short ones.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn lookup_description(conn: &mut PgConnection, codes: &str) -> Result<String, Error> {
    if codes.is_empty() || codes == "0" {
        return Ok(String::new());
    }
    let long = descriptions(conn, codes, false).await?;
    if long.is_empty() || long == "0" {
        return descriptions(conn, codes, true).await;
    }
    Ok(long)
}

/// `CodeTypesService::getCodeTypeListForSystem`: OpenEMR's code types for
/// a FHIR system URL.
#[must_use]
pub fn types_for(system: &str) -> &'static [&'static str] {
    match system {
        "http://snomed.info/sct" => &["SNOMED-CT", "SNOMED", "SNOMED-PR"],
        "http://nucc.org/provider-taxonomy" => &["NUCC"],
        "http://loinc.org" => &["LOINC"],
        "http://www.nlm.nih.gov/research/umls/rxnorm" => &["RXCUI"],
        "http://hl7.org/fhir/sid/ndc" => &["NDC"],
        "http://ncicb.nci.nih.gov/xml/owl/EVS/Thesaurus.owl" => &["NCI-CONCEPT-ID"],
        "http://www.ama-assn.org/go/cpt" => &["CPT4"],
        "http://hl7.org/fhir/sid/icd-10" | "http://hl7.org/fhir/sid/icd-10-cm" => &["ICD10"],
        "http://hl7.org/fhir/sid/icd-9-cm" => &["ICD9"],
        "http://terminology.hl7.org/CodeSystem/data-absent-reason" => &["DataAbsentReason"],
        "http://terminology.hl7.org/CodeSystem/role-code" => &["RoleCode"],
        "http://terminology.hl7.org/CodeSystem/v3-ParticipationType" => &["ParticipationFunction"],
        "https://www.cdc.gov/nhsn/cdaportal/terminology/codesystem/hsloc.html" => &["HSOC"],
        _ => &[],
    }
}

/// `CodeTypesService::getSystemForCodeType` (a URL): the FHIR system of
/// a code type, else the OID `CODE_TYPE_OID` gives it.
#[must_use]
pub fn system_for(kind: Option<&str>) -> Option<&'static str> {
    let kind = kind?;
    let system = match kind {
        "SNOMED-CT" | "SNOMED" | "SNOMED-PR" => Some("http://snomed.info/sct"),
        "NUCC" => Some("http://nucc.org/provider-taxonomy"),
        "LOINC" => Some("http://loinc.org"),
        "RXNORM" | "RXCUI" => Some("http://www.nlm.nih.gov/research/umls/rxnorm"),
        "NDC" => Some("http://hl7.org/fhir/sid/ndc"),
        "NCI-CONCEPT-ID" => Some("http://ncicb.nci.nih.gov/xml/owl/EVS/Thesaurus.owl"),
        "CPT4" | "CPT" => Some("http://www.ama-assn.org/go/cpt"),
        "ICD10" => Some("http://hl7.org/fhir/sid/icd-10-cm"),
        "ICD9" | "ICD9-CM" => Some("http://hl7.org/fhir/sid/icd-9-cm"),
        "DataAbsentReason" => Some("http://terminology.hl7.org/CodeSystem/data-absent-reason"),
        "RoleCode" => Some("http://terminology.hl7.org/CodeSystem/role-code"),
        "ParticipationFunction" => {
            Some("http://terminology.hl7.org/CodeSystem/v3-ParticipationType")
        }
        "HSOC" => Some("https://www.cdc.gov/nhsn/cdaportal/terminology/codesystem/hsloc.html"),
        _ => None,
    };
    system.or_else(|| OIDS.iter().find(|(_, k)| *k == kind).map(|(oid, _)| *oid))
}

/// `CodeTypesService::CODE_TYPE_OID`, in order.
const OIDS: [(&str, &str); 36] = [
    ("2.16.840.1.113883.6.96", "SNOMED-CT"),
    ("2.16.840.1.113883.6.12", "CPT4"),
    ("2.16.840.1.113883.6.1", "LOINC"),
    ("2.16.840.1.113883.6.101", "NUCC"),
    ("2.16.840.1.113883.6.88", "RXNORM"),
    ("2.16.840.1.113883.6.90", "ICD10"),
    ("2.16.840.1.113883.6.103", "ICD9-CM"),
    ("2.16.840.1.113883.6.104", "ICD9-PCS"),
    ("2.16.840.1.113883.6.4", "ICD10-PCS"),
    ("2.16.840.1.113883.6.14", "HCP"),
    ("2.16.840.1.113883.6.285", "HCPCS"),
    ("2.16.840.1.113883.5.2", "HL7 Marital Status"),
    ("2.16.840.1.113883.12.292", "CVX"),
    ("2.16.840.1.113883.5.83", "HITSP C80 Observation Status"),
    ("2.16.840.1.113883.3.26.1.1", "NCI Thesaurus"),
    ("2.16.840.1.113883.3.88.12.80.20", "FDA"),
    ("2.16.840.1.113883.4.9", "UNII"),
    ("2.16.840.1.113883.6.69", "NDC"),
    ("2.16.840.1.113883.5.14", "HL7 ActStatus"),
    ("2.16.840.1.113883.6.259", "HL7 Healthcare Service Location"),
    ("2.16.840.1.113883.12.112", "DischargeDisposition"),
    ("2.16.840.1.113883.5.4", "HL7 Act Code"),
    ("2.16.840.1.113883.1.11.18877", "HL7 Relationship Code"),
    ("2.16.840.1.113883.6.238", "CDC Race"),
    ("2.16.840.1.113883.6.177", "NLM MeSH"),
    ("2.16.840.1.113883.5.1076", "Religious Affiliation"),
    (
        "2.16.840.1.113883.1.11.19717",
        "HL7 ActNoImmunicationReason",
    ),
    ("2.16.840.1.113883.3.88.12.80.33", "NUBC"),
    (
        "2.16.840.1.113883.1.11.78",
        "HL7 Observation Interpretation",
    ),
    ("2.16.840.1.113883.3.221.5", "Source of Payment Typology"),
    ("2.16.840.1.113883.6.13", "CDT"),
    ("2.16.840.1.113883.18.2", "AdministrativeSex"),
    ("2.16.840.1.113883.5.1", "AdministrativeGender"),
    ("2.16.840.1.114222.4.11.7900", "IndustryODH"),
    ("2.16.840.1.114222.4.11.7901", "OccupationODH"),
    ("2.16.840.1.114222.4.11.1066", "HealthCareProviderTaxonomy"),
];

#[cfg(test)]
mod tests {
    use super::system_for;

    #[test]
    fn systems_are_urls_else_oids() {
        assert_eq!(
            system_for(Some("ICD10")),
            Some("http://hl7.org/fhir/sid/icd-10-cm")
        );
        assert_eq!(system_for(Some("CVX")), Some("2.16.840.1.113883.12.292"));
        assert_eq!(system_for(Some("NOPE")), None);
        assert_eq!(system_for(None), None);
    }
}
