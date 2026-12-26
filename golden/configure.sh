#!/bin/sh
# Turn on the APIs in the golden OpenEMR, with the settings the Rust side
# of each case uses (openemr-server/tests/oauth.rs, `golden_cases`).
set -eu
compose="${CONTAINER_COMPOSE:-podman compose} -p openemr-golden -f $(dirname "$0")/compose.yaml"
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
UPDATE issue_encounter SET uuid = UNHEX(CONCAT('00000000000041008000', LPAD(id, 12, '0'))), updated_at = updated_at WHERE pid BETWEEN 9801 AND 9809;
UPDATE form_vitals SET uuid = UNHEX(CONCAT('0000000000004000B000', LPAD(id, 12, '0'))) WHERE pid BETWEEN 9801 AND 9809;
-- Two patients' home location uuids, fixed (tests/oauth.rs does the same).
DELETE FROM uuid_mapping WHERE resource = 'Location' AND HEX(target_uuid) IN ('00000000000040008000000000009801', '00000000000040008000000000009803');
DELETE FROM uuid_registry WHERE HEX(uuid) LIKE '00000000000045008000%';
INSERT INTO uuid_mapping (uuid, resource, resource_path, `table`, target_uuid, created) VALUES
(UNHEX('00000000000045008000000000009801'), 'Location', NULL, 'patient_data', UNHEX('00000000000040008000000000009801'), NOW()),
(UNHEX('00000000000045008000000000009803'), 'Location', NULL, 'patient_data', UNHEX('00000000000040008000000000009803'), NOW());
INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created)
SELECT uuid, 'patient_data', 'uuid', '', '', 0, 1, NOW() FROM uuid_mapping WHERE HEX(uuid) LIKE '00000000000045008000%';
UPDATE person SET uuid = UNHEX(CONCAT('00000000000047008000', LPAD(id, 12, '0'))) WHERE id BETWEEN 9801 AND 9809;
UPDATE contact_telecom SET `system` = IF(id = 9803, 'email', 'phone'), `use` = IF(id = 9802, 'mobile', 'home') WHERE id BETWEEN 9801 AND 9809;
UPDATE contact_address SET `use` = 'home' WHERE id IN (9807, 9808);
UPDATE care_teams SET uuid = UNHEX(CONCAT('00000000000046008000', LPAD(id, 12, '0'))), date_updated = date_updated WHERE id BETWEEN 9801 AND 9809;
-- A column named `user`, which PostgreSQL would quote.
UPDATE form_care_plan SET `user` = IF(id IN (9871, 9873), 'gold_prac', '') WHERE id IN (9871, 9872, 9873, 9874);
-- The smoking histories' and observations' uuids, fixed and registered.
UPDATE history_data SET uuid = UNHEX(CONCAT('00000000000043008000', LPAD(id, 12, '0'))) WHERE pid BETWEEN 9801 AND 9809;
DELETE FROM uuid_mapping WHERE `table` = 'history_data' AND HEX(target_uuid) LIKE '00000000000043008000%';
DELETE FROM uuid_registry WHERE HEX(uuid) LIKE '00000000000044008000%';
INSERT INTO uuid_mapping (uuid, resource, resource_path, `table`, target_uuid, created) VALUES
(UNHEX('00000000000044008000000000098010'), 'Observation', 'category=social-history&code=72166-2', 'history_data', UNHEX('00000000000043008000000000009801'), NOW()),
(UNHEX('00000000000044008000000000098011'), 'Observation', 'category=social-history&code=401201003', 'history_data', UNHEX('00000000000043008000000000009801'), NOW()),
(UNHEX('00000000000044008000000000098020'), 'Observation', 'category=social-history&code=72166-2', 'history_data', UNHEX('00000000000043008000000000009802'), NOW()),
(UNHEX('00000000000044008000000000098021'), 'Observation', 'category=social-history&code=401201003', 'history_data', UNHEX('00000000000043008000000000009802'), NOW()),
(UNHEX('00000000000044008000000000098030'), 'Observation', 'category=social-history&code=72166-2', 'history_data', UNHEX('00000000000043008000000000009803'), NOW()),
(UNHEX('00000000000044008000000000098031'), 'Observation', 'category=social-history&code=401201003', 'history_data', UNHEX('00000000000043008000000000009803'), NOW()),
(UNHEX('00000000000044008000000000098050'), 'Observation', 'category=social-history&code=72166-2', 'history_data', UNHEX('00000000000043008000000000009805'), NOW()),
(UNHEX('00000000000044008000000000098051'), 'Observation', 'category=social-history&code=401201003', 'history_data', UNHEX('00000000000043008000000000009805'), NOW());
INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created)
SELECT uuid, 'history_data', 'uuid', '', '', 0, 1, NOW() FROM uuid_mapping WHERE HEX(uuid) LIKE '00000000000044008000%';
-- The vital sign observations' uuids, fixed (tests/oauth.rs does the same),
-- and registered as mapped, which OpenEMR's read by id needs.
DELETE FROM uuid_registry WHERE HEX(uuid) LIKE '00000000000042008000%';
DELETE FROM uuid_mapping WHERE `table` = 'form_vitals' AND HEX(target_uuid) LIKE '0000000000004000B000%';
INSERT INTO uuid_mapping (uuid, resource, resource_path, `table`, target_uuid, created) VALUES
(UNHEX('00000000000042008000000000980100'), 'Observation', 'category=vital-signs&code=85353-1', 'form_vitals', UNHEX('0000000000004000B000000000009801'), NOW()),
(UNHEX('00000000000042008000000000980101'), 'Observation', 'category=vital-signs&code=9279-1', 'form_vitals', UNHEX('0000000000004000B000000000009801'), NOW()),
(UNHEX('00000000000042008000000000980102'), 'Observation', 'category=vital-signs&code=8867-4', 'form_vitals', UNHEX('0000000000004000B000000000009801'), NOW()),
(UNHEX('00000000000042008000000000980103'), 'Observation', 'category=vital-signs&code=2708-6', 'form_vitals', UNHEX('0000000000004000B000000000009801'), NOW()),
(UNHEX('00000000000042008000000000980104'), 'Observation', 'category=vital-signs&code=59408-5', 'form_vitals', UNHEX('0000000000004000B000000000009801'), NOW()),
(UNHEX('00000000000042008000000000980105'), 'Observation', 'category=vital-signs&code=8310-5', 'form_vitals', UNHEX('0000000000004000B000000000009801'), NOW()),
(UNHEX('00000000000042008000000000980106'), 'Observation', 'category=vital-signs&code=8327-9', 'form_vitals', UNHEX('0000000000004000B000000000009801'), NOW()),
(UNHEX('00000000000042008000000000980107'), 'Observation', 'category=vital-signs&code=8302-2', 'form_vitals', UNHEX('0000000000004000B000000000009801'), NOW()),
(UNHEX('00000000000042008000000000980108'), 'Observation', 'category=vital-signs&code=9843-4', 'form_vitals', UNHEX('0000000000004000B000000000009801'), NOW()),
(UNHEX('00000000000042008000000000980109'), 'Observation', 'category=vital-signs&code=29463-7', 'form_vitals', UNHEX('0000000000004000B000000000009801'), NOW()),
(UNHEX('00000000000042008000000000980110'), 'Observation', 'category=vital-signs&code=39156-5', 'form_vitals', UNHEX('0000000000004000B000000000009801'), NOW()),
(UNHEX('00000000000042008000000000980111'), 'Observation', 'category=vital-signs&code=85354-9', 'form_vitals', UNHEX('0000000000004000B000000000009801'), NOW()),
(UNHEX('00000000000042008000000000980112'), 'Observation', 'category=vital-signs&code=8289-1', 'form_vitals', UNHEX('0000000000004000B000000000009801'), NOW()),
(UNHEX('00000000000042008000000000980113'), 'Observation', 'category=vital-signs&code=59576-9', 'form_vitals', UNHEX('0000000000004000B000000000009801'), NOW()),
(UNHEX('00000000000042008000000000980114'), 'Observation', 'category=vital-signs&code=77606-2', 'form_vitals', UNHEX('0000000000004000B000000000009801'), NOW()),
(UNHEX('00000000000042008000000000980200'), 'Observation', 'category=vital-signs&code=85353-1', 'form_vitals', UNHEX('0000000000004000B000000000009802'), NOW()),
(UNHEX('00000000000042008000000000980201'), 'Observation', 'category=vital-signs&code=9279-1', 'form_vitals', UNHEX('0000000000004000B000000000009802'), NOW()),
(UNHEX('00000000000042008000000000980202'), 'Observation', 'category=vital-signs&code=8867-4', 'form_vitals', UNHEX('0000000000004000B000000000009802'), NOW()),
(UNHEX('00000000000042008000000000980203'), 'Observation', 'category=vital-signs&code=2708-6', 'form_vitals', UNHEX('0000000000004000B000000000009802'), NOW()),
(UNHEX('00000000000042008000000000980204'), 'Observation', 'category=vital-signs&code=59408-5', 'form_vitals', UNHEX('0000000000004000B000000000009802'), NOW()),
(UNHEX('00000000000042008000000000980205'), 'Observation', 'category=vital-signs&code=8310-5', 'form_vitals', UNHEX('0000000000004000B000000000009802'), NOW()),
(UNHEX('00000000000042008000000000980206'), 'Observation', 'category=vital-signs&code=8327-9', 'form_vitals', UNHEX('0000000000004000B000000000009802'), NOW()),
(UNHEX('00000000000042008000000000980207'), 'Observation', 'category=vital-signs&code=8302-2', 'form_vitals', UNHEX('0000000000004000B000000000009802'), NOW()),
(UNHEX('00000000000042008000000000980208'), 'Observation', 'category=vital-signs&code=9843-4', 'form_vitals', UNHEX('0000000000004000B000000000009802'), NOW()),
(UNHEX('00000000000042008000000000980209'), 'Observation', 'category=vital-signs&code=29463-7', 'form_vitals', UNHEX('0000000000004000B000000000009802'), NOW()),
(UNHEX('00000000000042008000000000980210'), 'Observation', 'category=vital-signs&code=39156-5', 'form_vitals', UNHEX('0000000000004000B000000000009802'), NOW()),
(UNHEX('00000000000042008000000000980211'), 'Observation', 'category=vital-signs&code=85354-9', 'form_vitals', UNHEX('0000000000004000B000000000009802'), NOW()),
(UNHEX('00000000000042008000000000980212'), 'Observation', 'category=vital-signs&code=8289-1', 'form_vitals', UNHEX('0000000000004000B000000000009802'), NOW()),
(UNHEX('00000000000042008000000000980213'), 'Observation', 'category=vital-signs&code=59576-9', 'form_vitals', UNHEX('0000000000004000B000000000009802'), NOW()),
(UNHEX('00000000000042008000000000980214'), 'Observation', 'category=vital-signs&code=77606-2', 'form_vitals', UNHEX('0000000000004000B000000000009802'), NOW()),
(UNHEX('00000000000042008000000000980300'), 'Observation', 'category=vital-signs&code=85353-1', 'form_vitals', UNHEX('0000000000004000B000000000009803'), NOW()),
(UNHEX('00000000000042008000000000980301'), 'Observation', 'category=vital-signs&code=9279-1', 'form_vitals', UNHEX('0000000000004000B000000000009803'), NOW()),
(UNHEX('00000000000042008000000000980302'), 'Observation', 'category=vital-signs&code=8867-4', 'form_vitals', UNHEX('0000000000004000B000000000009803'), NOW()),
(UNHEX('00000000000042008000000000980303'), 'Observation', 'category=vital-signs&code=2708-6', 'form_vitals', UNHEX('0000000000004000B000000000009803'), NOW()),
(UNHEX('00000000000042008000000000980304'), 'Observation', 'category=vital-signs&code=59408-5', 'form_vitals', UNHEX('0000000000004000B000000000009803'), NOW()),
(UNHEX('00000000000042008000000000980305'), 'Observation', 'category=vital-signs&code=8310-5', 'form_vitals', UNHEX('0000000000004000B000000000009803'), NOW()),
(UNHEX('00000000000042008000000000980306'), 'Observation', 'category=vital-signs&code=8327-9', 'form_vitals', UNHEX('0000000000004000B000000000009803'), NOW()),
(UNHEX('00000000000042008000000000980307'), 'Observation', 'category=vital-signs&code=8302-2', 'form_vitals', UNHEX('0000000000004000B000000000009803'), NOW()),
(UNHEX('00000000000042008000000000980308'), 'Observation', 'category=vital-signs&code=9843-4', 'form_vitals', UNHEX('0000000000004000B000000000009803'), NOW()),
(UNHEX('00000000000042008000000000980309'), 'Observation', 'category=vital-signs&code=29463-7', 'form_vitals', UNHEX('0000000000004000B000000000009803'), NOW()),
(UNHEX('00000000000042008000000000980310'), 'Observation', 'category=vital-signs&code=39156-5', 'form_vitals', UNHEX('0000000000004000B000000000009803'), NOW()),
(UNHEX('00000000000042008000000000980311'), 'Observation', 'category=vital-signs&code=85354-9', 'form_vitals', UNHEX('0000000000004000B000000000009803'), NOW()),
(UNHEX('00000000000042008000000000980312'), 'Observation', 'category=vital-signs&code=8289-1', 'form_vitals', UNHEX('0000000000004000B000000000009803'), NOW()),
(UNHEX('00000000000042008000000000980313'), 'Observation', 'category=vital-signs&code=59576-9', 'form_vitals', UNHEX('0000000000004000B000000000009803'), NOW()),
(UNHEX('00000000000042008000000000980314'), 'Observation', 'category=vital-signs&code=77606-2', 'form_vitals', UNHEX('0000000000004000B000000000009803'), NOW()),
(UNHEX('00000000000042008000000000980400'), 'Observation', 'category=vital-signs&code=85353-1', 'form_vitals', UNHEX('0000000000004000B000000000009804'), NOW()),
(UNHEX('00000000000042008000000000980401'), 'Observation', 'category=vital-signs&code=9279-1', 'form_vitals', UNHEX('0000000000004000B000000000009804'), NOW()),
(UNHEX('00000000000042008000000000980402'), 'Observation', 'category=vital-signs&code=8867-4', 'form_vitals', UNHEX('0000000000004000B000000000009804'), NOW()),
(UNHEX('00000000000042008000000000980403'), 'Observation', 'category=vital-signs&code=2708-6', 'form_vitals', UNHEX('0000000000004000B000000000009804'), NOW()),
(UNHEX('00000000000042008000000000980404'), 'Observation', 'category=vital-signs&code=59408-5', 'form_vitals', UNHEX('0000000000004000B000000000009804'), NOW()),
(UNHEX('00000000000042008000000000980405'), 'Observation', 'category=vital-signs&code=8310-5', 'form_vitals', UNHEX('0000000000004000B000000000009804'), NOW()),
(UNHEX('00000000000042008000000000980406'), 'Observation', 'category=vital-signs&code=8327-9', 'form_vitals', UNHEX('0000000000004000B000000000009804'), NOW()),
(UNHEX('00000000000042008000000000980407'), 'Observation', 'category=vital-signs&code=8302-2', 'form_vitals', UNHEX('0000000000004000B000000000009804'), NOW()),
(UNHEX('00000000000042008000000000980408'), 'Observation', 'category=vital-signs&code=9843-4', 'form_vitals', UNHEX('0000000000004000B000000000009804'), NOW()),
(UNHEX('00000000000042008000000000980409'), 'Observation', 'category=vital-signs&code=29463-7', 'form_vitals', UNHEX('0000000000004000B000000000009804'), NOW()),
(UNHEX('00000000000042008000000000980410'), 'Observation', 'category=vital-signs&code=39156-5', 'form_vitals', UNHEX('0000000000004000B000000000009804'), NOW()),
(UNHEX('00000000000042008000000000980411'), 'Observation', 'category=vital-signs&code=85354-9', 'form_vitals', UNHEX('0000000000004000B000000000009804'), NOW()),
(UNHEX('00000000000042008000000000980412'), 'Observation', 'category=vital-signs&code=8289-1', 'form_vitals', UNHEX('0000000000004000B000000000009804'), NOW()),
(UNHEX('00000000000042008000000000980413'), 'Observation', 'category=vital-signs&code=59576-9', 'form_vitals', UNHEX('0000000000004000B000000000009804'), NOW()),
(UNHEX('00000000000042008000000000980414'), 'Observation', 'category=vital-signs&code=77606-2', 'form_vitals', UNHEX('0000000000004000B000000000009804'), NOW());
INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created)
SELECT uuid, 'form_vitals', 'uuid', '', '', 0, 1, NOW() FROM uuid_mapping WHERE HEX(uuid) LIKE '00000000000042008000%';
UPDATE lists SET uuid = UNHEX(CONCAT('0000000000004000C000', LPAD(id, 12, '0'))), modifydate = modifydate WHERE pid BETWEEN 9801 AND 9809;
UPDATE lists SET `user` = 'gold_prac', modifydate = '2025-01-02 10:05:00' WHERE id = 9801;
UPDATE lists SET `user` = 'nobody', modifydate = '2025-01-05 10:05:00' WHERE id = 9804;
UPDATE lists SET `user` = 'gold_prac', modifydate = '2025-01-06 10:05:00' WHERE id = 9805;
UPDATE lists SET `user` = '', modifydate = '2025-01-08 10:05:00' WHERE id = 9807;
UPDATE lists SET reaction = 'nausea', modifydate = '2025-01-04 10:05:00' WHERE id = 9803;
UPDATE immunizations SET uuid = UNHEX(CONCAT('0000000000004000E000', LPAD(id, 12, '0'))), update_date = update_date WHERE id BETWEEN 9801 AND 9899;
UPDATE drugs SET uuid = UNHEX(CONCAT('0000000000004000F000', LPAD(drug_id, 12, '0'))), last_updated = last_updated WHERE drug_id BETWEEN 9801 AND 9899;
UPDATE users SET uuid = UNHEX('00000000000040018900000000009601') WHERE id = 9601;
UPDATE drug_sales SET uuid = UNHEX(CONCAT('0000000000004000F100', LPAD(sale_id, 12, '0'))), last_updated = last_updated WHERE sale_id BETWEEN 9790 AND 9809;
UPDATE drug_sales SET `user` = IF(sale_id = 9792, 'nobody', 'gold_prac'), last_updated = last_updated WHERE sale_id IN (9791, 9792, 9793);
UPDATE facility_user_ids SET uuid = UNHEX(CONCAT('0000000000004000F200', LPAD(id, 12, '0'))), last_updated = last_updated WHERE id BETWEEN 9801 AND 9809;
UPDATE questionnaire_repository SET uuid = UNHEX(CONCAT('0000000000004000F400', LPAD(id, 12, '0'))), modified_date = modified_date WHERE id BETWEEN 9801 AND 9809;
UPDATE questionnaire_response SET uuid = UNHEX(CONCAT('0000000000004000F500', LPAD(id, 12, '0'))), last_updated = last_updated WHERE id BETWEEN 9801 AND 9809;
UPDATE task SET uuid = UNHEX(CONCAT('0000000000004000F300', LPAD(id, 12, '0'))), last_modified = last_modified WHERE id BETWEEN 9801 AND 9809;
UPDATE task SET focus_uuid = UNHEX('00000000000049998000000000009801'), last_modified = last_modified WHERE id = 9801;
UPDATE task SET owner_uuid = UNHEX('00000000000040018900000000009601'), requester_uuid = UNHEX('00000000000040018900000000009601'), last_modified = last_modified WHERE id = 9801;
UPDATE task SET part_of_uuid = UNHEX('0000000000004000F300000000009801'), last_modified = last_modified WHERE id = 9802;
UPDATE task_input SET value_uuid = UNHEX('00000000000049998000000000009801') WHERE id = 9801;
DELETE FROM uuid_mapping WHERE resource = 'Group' AND target_uuid = UNHEX('00000000000040018900000000009601');
INSERT INTO uuid_mapping (uuid, resource, `table`, target_uuid, created) VALUES (UNHEX('00000000000045088000000000009601'), 'Group', 'users', UNHEX('00000000000040018900000000009601'), '2025-01-02 10:00:00');
UPDATE prescriptions SET uuid = UNHEX(CONCAT('00000000000040018000', LPAD(id, 12, '0'))) WHERE id > 9800;
UPDATE prescriptions SET `interval` = 1 WHERE id = 9803;
UPDATE procedure_order SET uuid = UNHEX(CONCAT('00000000000040028000', LPAD(procedure_order_id, 12, '0'))) WHERE procedure_order_id > 9800;
UPDATE procedure_report SET uuid = UNHEX(CONCAT('00000000000040029000', LPAD(procedure_report_id, 12, '0'))) WHERE procedure_report_id > 9800;
UPDATE procedure_specimen SET uuid = UNHEX(CONCAT('0000000000004002C000', LPAD(procedure_specimen_id, 12, '0'))), updated_at = updated_at WHERE procedure_specimen_id BETWEEN 9801 AND 9809;
UPDATE form_clinical_notes SET uuid = UNHEX(CONCAT('0000000000004002E000', LPAD(id, 12, '0'))), `user` = IF(id IN (9801, 9804), 'gold_prac', 'nobody'), last_updated = last_updated WHERE id BETWEEN 9801 AND 9809;
UPDATE documents SET uuid = UNHEX(CONCAT('0000000000004002F000', LPAD(id, 12, '0'))), revision = revision WHERE id BETWEEN 9786 AND 9809;
UPDATE form_observation SET uuid = UNHEX(CONCAT('00000000000040038000', LPAD(id, 12, '0'))), `user` = IF(id = 9804, '', 'gold_prac') WHERE id BETWEEN 9801 AND 9809;
UPDATE patient_treatment_intervention_preferences SET uuid = UNHEX(CONCAT('00000000000040039000', LPAD(id, 12, '0'))), effective_datetime = effective_datetime WHERE id BETWEEN 9801 AND 9809;
UPDATE patient_care_experience_preferences SET uuid = UNHEX(CONCAT('0000000000004003A000', LPAD(id, 12, '0'))), effective_datetime = effective_datetime WHERE id BETWEEN 9801 AND 9809;
UPDATE form_history_sdoh SET uuid = UNHEX(CONCAT('0000000000004003D000', LPAD(id, 12, '0'))), updated_at = updated_at WHERE id BETWEEN 9801 AND 9809;
DELETE FROM uuid_registry WHERE uuid IN (SELECT uuid FROM uuid_mapping WHERE `table` = 'form_history_sdoh');
DELETE FROM uuid_mapping WHERE `table` = 'form_history_sdoh';
INSERT INTO uuid_mapping (uuid, resource, resource_path, `table`, target_uuid, created) VALUES (UNHEX('0000000000004003E000000000009801'), 'Observation', 'category=social-history&code=82810-3', 'form_history_sdoh', UNHEX('0000000000004003D000000000009801'), NOW()), (UNHEX('0000000000004003E000000000009802'), 'Observation', 'category=social-history&code=86645-9', 'form_history_sdoh', UNHEX('0000000000004003D000000000009801'), NOW()), (UNHEX('0000000000004003E000000000009803'), 'Observation', 'category=social-history&code=82810-3', 'form_history_sdoh', UNHEX('0000000000004003D000000000009802'), NOW());
INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created) SELECT uuid, 'form_history_sdoh', 'uuid', '', '', 0, 1, NOW() FROM uuid_mapping WHERE `table` = 'form_history_sdoh';
UPDATE procedure_result SET uuid = UNHEX(CONCAT('0000000000004002A000', LPAD(procedure_result_id, 12, '0'))) WHERE procedure_result_id > 9800;
UPDATE procedure_providers SET uuid = UNHEX(CONCAT('0000000000004002B000', LPAD(ppid, 12, '0'))) WHERE ppid > 9800;
UPDATE procedure_result SET `range` = '70-99' WHERE procedure_result_id = 9801;
-- Registered, which OpenEMR's FHIR read by id needs.
DELETE FROM uuid_registry WHERE HEX(uuid) LIKE '00000000000040029000%';
INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created)
SELECT uuid, 'procedure_report', 'procedure_report_id', '', '', 0, 0, NOW() FROM procedure_report WHERE procedure_report_id > 9800;
DELETE FROM uuid_registry WHERE HEX(uuid) LIKE '0000000000004002A000%';
INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created)
SELECT uuid, 'procedure_result', 'procedure_result_id', '', '', 0, 0, NOW() FROM procedure_result WHERE procedure_result_id > 9800;
UPDATE insurance_companies SET uuid = UNHEX(CONCAT('00000000000040038000', LPAD(id, 12, '0'))), last_updated = last_updated WHERE id > 9850;
UPDATE openemr_postcalendar_events SET uuid = UNHEX(CONCAT('0000000000004000D000', LPAD(pc_eid, 12, '0'))) WHERE pc_eid BETWEEN 9801 AND 9899;
UPDATE employer_data SET uuid = UNHEX(CONCAT('00000000000040048000', LPAD(id, 12, '0'))) WHERE id > 9800;
UPDATE insurance_data SET uuid = UNHEX(CONCAT('00000000000040058000', LPAD(id, 12, '0'))) WHERE id > 9700;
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
ALTER TABLE prescriptions AUTO_INCREMENT = 1;
ALTER TABLE insurance_data AUTO_INCREMENT = 1;
ALTER TABLE pnotes AUTO_INCREMENT = 1;
ALTER TABLE transactions AUTO_INCREMENT = 1;
UPDATE transactions SET uuid = UNHEX(CONCAT('0000000000004002D000', LPAD(id, 12, '0'))) WHERE id IN (9801, 9802, 9803);
UPDATE contact_address SET `use` = 'home' WHERE id IN (9802, 9803, 9804);
SQL
# The documents' files (golden/fixtures.sql), unencrypted; 9804 has none.
$compose exec -T openemr sh -s <<'SH'
cd /var/www/localhost/htdocs/openemr/sites/default/documents
mkdir -p 9801 9802
for id in 9801 9803 9806 9807 9808; do printf 'Synthetic file %s\n' "$id" > 9801/gold-$id; done
printf '%%PDF-1.4 synthetic\n' > 9801/gold-9802
printf 'Synthetic file 9805\n' > 9802/gold-9805
chown -R apache:apache 9801 9802
SH
echo "configured"
