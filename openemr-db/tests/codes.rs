//! Code descriptions in a database, from each kind of code set
//! (`AP6.65`, `custom/code_types.inc.php`, `lookup_code_descriptions`).

use openemr_db::codes::{lookup_description, types_for};
use sqlx::PgPool;

/// One code in each set, with a stand-in that must not be picked beside it:
/// inactive, of an older revision, not valid for coding, or of another kind.
/// The SNOMED tables are made as OpenEMR's loader makes them.
const SETS: &str = "
INSERT INTO code_types (ct_key, ct_id, ct_seq, ct_external, ct_active) VALUES
  ('ZZ-SCT-OLD', 9401, 9401, 2, 1), ('ZZ-SCT-SYN', 9402, 9402, 7, 1),
  ('ZZ-SCT-PR', 9403, 9403, 9, 1), ('ZZ-OFF', 9404, 9404, 0, 0),
  ('ZZ-NONE', 9405, 9405, 99, 1), ('ZZ-OWN', 9406, 9406, 0, 1);
UPDATE code_types SET ct_active = 1 WHERE ct_id BETWEEN 1 AND 114;
INSERT INTO codes (code_type, code, modifier, code_text, code_text_short) VALUES
  (9406, 'ZZ1', '', 'Synthetic long', 'Synthetic short'),
  (9406, 'ZZ2', '', '', 'Only short'),
  (9406, 'ZZ3', '25', 'With modifier', ''),
  (9406, 'ZZ4', 'ÁB', 'Synthetic modifier', ''),
  (9404, 'ZZ1', '', 'Of a type switched off', '');
INSERT INTO icd9_dx_code (formatted_dx_code, long_desc, active, revision) VALUES
  ('ZZ.9', 'Older ICD-9', 1, 1), ('ZZ.9', 'Newer ICD-9', 1, 2), ('ZZ.9', 'Inactive', 0, 3);
INSERT INTO icd9_sg_code (formatted_sg_code, long_desc, active, revision) VALUES
  ('ZZ.8', 'ICD-9 procedure', 1, 1);
INSERT INTO icd10_dx_order_code (formatted_dx_code, long_desc, active, valid_for_coding, revision)
  VALUES ('ZZ.10', 'ICD-10', 1, '1', 1), ('ZZ.10', 'A heading', 1, '0', 2);
INSERT INTO icd10_pcs_order_code (pcs_code, long_desc, active, valid_for_coding, revision)
  VALUES ('ZZPCS', 'ICD-10 procedure', 1, '1', 1);
INSERT INTO valueset (nqf_code, code, code_system, code_type, valueset, description)
  VALUES ('zz', 'ZZVS', 'zz', 'zz', 'zz', 'Of a value set');
INSERT INTO valueset_oid (nqf_code, code, code_system, code_type, valueset, description)
  VALUES ('zz', 'ZZOID', 'zz', 'zz', 'zz', 'A value set');";

const SNOMED: &str = "
CREATE TABLE sct_concepts (conceptid bigint, fullyspecifiedname text);
CREATE TABLE sct_descriptions (conceptid bigint, term text, descriptionstatus int,
  descriptiontype int);
CREATE TABLE sct2_description (conceptid bigint, term text, active int);
INSERT INTO sct_concepts VALUES (1, 'Zz (DISORDER)'), (2, 'Zz (Procédure)');
INSERT INTO sct_descriptions VALUES (1, 'Old disorder', 0, 1), (1, 'Old synonym', 0, 3),
  (2, 'Old procedure', 0, 1);
INSERT INTO sct2_description VALUES (3, 'New (Disórder)', 1), (4, 'New (PROCEDURE)', 1),
  (3, 'Retired (disorder)', 0);";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_code_is_described_from_its_types_own_set() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    let mut tx = pool.begin().await.expect("begin");
    sqlx::raw_sql(SETS).execute(&mut *tx).await.expect("sets");
    // Without the tables SNOMED is loaded into, its codes have no text.
    for codes in ["ZZ-SCT-OLD:1", "SNOMED:3"] {
        assert_eq!(lookup_description(&mut tx, codes).await.expect("none"), "");
    }
    sqlx::raw_sql(SNOMED)
        .execute(&mut *tx)
        .await
        .expect("SNOMED");
    for (codes, text) in [
        ("ZZ-OWN:ZZ1", "Synthetic long"),
        ("ZZ-OWN:zz1", "Synthetic long"),
        ("zz-own:ZZ1", ""),
        ("ZZ-OWN:žz1", "Synthetic long"),
        ("ZZ-OWN:zz4:ab", "Synthetic modifier"),
        ("ZZ-OWN:zz4:ac", ""),
        ("ZZ-OWN:ZZ2", "Only short"),
        ("ZZ-OWN:ZZ3:25", "With modifier"),
        ("ZZ-OWN:ZZ3:26", ""),
        ("ZZ-OWN:ZZ1;ICD10:ZZ.10", "Synthetic long; ICD-10"),
        ("ZZ-OFF:ZZ1", ""),
        ("ZZ-NONE:ZZ1", ""),
        ("ZZ-UNKNOWN:ZZ1", ""),
        ("ICD9:ZZ.9", "Newer ICD-9"),
        ("ICD9-SG:ZZ.8", "ICD-9 procedure"),
        ("ICD10-PCS:ZZPCS", "ICD-10 procedure"),
        ("VALUESET:ZZVS", "Of a value set"),
        ("OID:ZZOID", "A value set"),
        ("ZZ-SCT-OLD:1", "Old disorder"),
        ("ZZ-SCT-OLD:2", ""),
        ("ZZ-SCT-SYN:1", "Old synonym"),
        ("ZZ-SCT-PR:2", "Old procedure"),
        ("SNOMED:3", "New (Disórder)"),
        ("SNOMED:4", ""),
        ("SNOMED-CT:4", "New (PROCEDURE)"),
        ("SNOMED-PR:4", "New (PROCEDURE)"),
        ("", ""),
        ("0", ""),
    ] {
        let found = lookup_description(&mut tx, codes).await.expect(codes);
        assert_eq!(found, text, "{codes}");
    }
    tx.rollback().await.expect("rolled back");
}

#[test]
fn a_type_of_a_system_is_of_that_system() {
    let systems = [
        "http://snomed.info/sct",
        "http://nucc.org/provider-taxonomy",
        "http://loinc.org",
        "http://www.nlm.nih.gov/research/umls/rxnorm",
        "http://hl7.org/fhir/sid/ndc",
        "http://ncicb.nci.nih.gov/xml/owl/EVS/Thesaurus.owl",
        "http://www.ama-assn.org/go/cpt",
        "http://hl7.org/fhir/sid/icd-10-cm",
        "http://hl7.org/fhir/sid/icd-9-cm",
        "http://terminology.hl7.org/CodeSystem/data-absent-reason",
        "http://terminology.hl7.org/CodeSystem/role-code",
        "http://terminology.hl7.org/CodeSystem/v3-ParticipationType",
        "https://www.cdc.gov/nhsn/cdaportal/terminology/codesystem/hsloc.html",
    ];
    for system in systems {
        let types = types_for(system);
        assert!(!types.is_empty(), "{system}");
        for kind in types {
            assert_eq!(openemr_db::codes::system_for(Some(kind)), Some(system));
        }
    }
    assert_eq!(types_for("http://hl7.org/fhir/sid/icd-10"), ["ICD10"]);
    assert_eq!(types_for("urn:unknown"), [""; 0]);
}
