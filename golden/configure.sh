#!/bin/sh
# Turn on the APIs in the golden OpenEMR, with the settings the Rust side
# of each case uses (openemr-server/tests/oauth.rs, `golden_cases`).
set -eu
compose="docker compose -p openemr-golden -f $(dirname "$0")/compose.yaml"
$compose exec -T mariadb mariadb -uroot -pgolden-root openemr <<'SQL'
UPDATE globals SET gl_value = '1' WHERE gl_name IN ('rest_api', 'rest_fhir_api');
UPDATE globals SET gl_value = 'https://emr.example' WHERE gl_name = 'site_addr_oath';
SQL
$compose exec -T mariadb mariadb -uroot -pgolden-root openemr < "$(dirname "$0")/fixtures.sql"
# What the fixtures cannot say in SQL both databases read: the patient
# uuids (the replay sets the same ones), a column named `use` and the
# counters.
$compose exec -T mariadb mariadb -uroot -pgolden-root openemr <<'SQL'
UPDATE patient_data SET uuid = UNHEX(CONCAT('00000000000040008000', LPAD(pid, 12, '0'))) WHERE pid BETWEEN 9801 AND 9809;
UPDATE patient_history SET uuid = UNHEX(CONCAT('00000000000040009000', LPAD(id, 12, '0'))) WHERE pid BETWEEN 9801 AND 9809;
UPDATE form_encounter SET uuid = UNHEX(CONCAT('0000000000004000A000', LPAD(id, 12, '0'))) WHERE pid BETWEEN 9801 AND 9809;
UPDATE form_vitals SET uuid = UNHEX(CONCAT('0000000000004000B000', LPAD(id, 12, '0'))) WHERE pid BETWEEN 9801 AND 9809;
UPDATE lists SET uuid = UNHEX(CONCAT('0000000000004000C000', LPAD(id, 12, '0'))), modifydate = modifydate WHERE pid BETWEEN 9801 AND 9809;
UPDATE lists SET `user` = 'gold_prac', modifydate = '2025-01-02 10:05:00' WHERE id = 9801;
UPDATE lists SET `user` = 'nobody', modifydate = '2025-01-05 10:05:00' WHERE id = 9804;
UPDATE lists SET `user` = 'gold_prac', modifydate = '2025-01-06 10:05:00' WHERE id = 9805;
UPDATE lists SET `user` = '', modifydate = '2025-01-08 10:05:00' WHERE id = 9807;
UPDATE lists SET reaction = 'nausea', modifydate = '2025-01-04 10:05:00' WHERE id = 9803;
UPDATE openemr_postcalendar_events SET uuid = UNHEX(CONCAT('0000000000004000D000', LPAD(pc_eid, 12, '0'))) WHERE pc_eid BETWEEN 9801 AND 9899;
UPDATE contact_address SET `use` = 'old' WHERE id = 9801;
-- MariaDB keeps a table's counter past deleted rows: start it again after the
-- largest id, as the replay's setval does, so a recorded new id is stable.
ALTER TABLE patient_data AUTO_INCREMENT = 1;
ALTER TABLE form_encounter AUTO_INCREMENT = 1;
ALTER TABLE forms AUTO_INCREMENT = 1;
ALTER TABLE form_soap AUTO_INCREMENT = 1;
ALTER TABLE form_vitals AUTO_INCREMENT = 1;
ALTER TABLE form_vital_details AUTO_INCREMENT = 1;
ALTER TABLE lists AUTO_INCREMENT = 1;
ALTER TABLE openemr_postcalendar_events AUTO_INCREMENT = 1;
UPDATE contact_address SET `use` = 'home' WHERE id IN (9802, 9803, 9804);
SQL
echo "configured"
