-- Rows the golden cases read, the same in PHP OpenEMR's MariaDB
-- (golden/configure.sh) and in this server's PostgreSQL (the replay,
-- openemr-server/tests/oauth.rs). Written in SQL both accept.
DELETE FROM users WHERE id BETWEEN 9601 AND 9604;
INSERT INTO users (id, username, authorized, fname, lname, title, npi, facility_id, active, abook_type, physician_type, email_direct, taxonomy)
VALUES
  (9601, 'gold_prac', 1, 'Gold', 'Prac', 'Dr.', '1234567893', 3, 1, '', 'attending_physician', '', '207Q00000X'),
  (9602, '', 0, 'Spec', 'Ialist', '', '1999999992', 0, 1, 'spe', NULL, '', '207Q00000X'),
  (9603, '', 0, 'Ven', 'Dor', '', '1888888881', 0, 1, 'vendor', NULL, '', '207Q00000X'),
  (9604, 'gold_nonpi', 1, 'No', 'Npi', '', '', 0, 1, '', NULL, '', '207Q00000X');
-- The vendor's ways to be reached, which the telecom and address searches find.
UPDATE users SET email = 'Ven.Dor@example.org', phone = '555-0131', phonew1 = '555-0132',
  phonecell = '555-0133', street = '9 Vendor Row', streetb = 'Unit 4', city = 'Dorville',
  state = 'VD', zip = '04321'
WHERE id = 9603;
DELETE FROM facility WHERE id > 3;
INSERT INTO facility (id, name, phone, fax, street, city, state, postal_code, country_code, federal_ein, email, facility_npi, color)
VALUES (9701, 'Golden Fixture Clinic', '555-0100', '555-0101', '1 Main St', 'Lakeside', 'CA', '90210', 'US', '12-3456789', 'clinic@example.org', '1234567893', '#FFCC00');
DELETE FROM users WHERE lname IN ('Postgold', 'Telegold');
DELETE FROM facility_user_ids WHERE id BETWEEN 9801 AND 9809 OR facility_id = 9701;
INSERT INTO facility_user_ids (id, uid, facility_id, field_id, field_value, date_created, last_updated)
VALUES
  (9801, 9601, 9701, 'provider_id', '9601', '2025-01-02 10:00:00', '2025-01-02 10:00:00'),
  (9802, 9601, 9701, 'role_code', '102L00000X', '2025-01-02 10:00:00', '2025-01-03 11:00:00'),
  (9803, 9601, 9701, 'specialty_code', '102L00000X', '2025-01-02 10:00:00', '2025-01-02 10:00:00'),
  (9804, 9604, 9701, 'provider_id', '9604', '2025-01-04 10:00:00', '2025-01-04 10:00:00');
DELETE FROM task_input WHERE task_id BETWEEN 9801 AND 9809 OR task_id IN (SELECT id FROM task WHERE patient_id BETWEEN 9801 AND 9809);
DELETE FROM task_output WHERE task_id BETWEEN 9801 AND 9809 OR task_id IN (SELECT id FROM task WHERE patient_id BETWEEN 9801 AND 9809);
DELETE FROM task WHERE id BETWEEN 9801 AND 9809 OR patient_id BETWEEN 9801 AND 9809;
INSERT INTO task (id, status, status_reason, business_status, intent, priority, code, code_system, description, patient_id, focus_type, owner_type, requester_type, authored_on, last_modified, version)
VALUES
  (9801, 'requested', 'Synthetic reason', 'Synthetic business', 'order', 'routine', 'fulfill', 'http://hl7.org/fhir/CodeSystem/task-code', 'Synthetic task', 9801, 'ServiceRequest', 'Practitioner', 'Practitioner', '2025-03-01 09:00:00', '2025-03-02 10:00:00', 3),
  (9802, 'accepted', NULL, NULL, 'order', NULL, NULL, NULL, NULL, 9801, NULL, NULL, NULL, '2025-03-03 09:00:00', '2025-03-03 09:00:00', 1),
  (9803, 'requested', NULL, NULL, 'order', NULL, NULL, NULL, 'No patient', NULL, NULL, NULL, NULL, '2025-03-04 09:00:00', '2025-03-04 09:00:00', 1),
  (9804, 'requested', NULL, NULL, 'order', NULL, NULL, NULL, 'Other patient', 9802, NULL, NULL, NULL, '2025-03-05 09:00:00', '2025-03-05 09:00:00', 1);
INSERT INTO task_input (id, task_id, seq, type_system, type_code, type_display, type_text, value_element, value_type, value_system, value_code, value_display, value_text)
VALUES
  (9801, 9801, 0, 'http://hl7.org/fhir/CodeSystem/task-code', 'fulfill', 'Fulfill', NULL, 'valueReference', 'ServiceRequest', NULL, NULL, 'Synthetic order', NULL),
  (9802, 9801, 1, NULL, NULL, NULL, 'Synthetic kind', 'valueCodeableConcept', NULL, 'http://example.org/kinds', 'k1', 'Kind one', 'Kind text'),
  (9803, 9801, 2, NULL, NULL, NULL, 'Synthetic note', 'valueString', NULL, NULL, NULL, NULL, 'Synthetic string');
INSERT INTO task_output (id, task_id, seq, type_system, type_code, type_display, type_text, value_element, value_text)
VALUES (9801, 9801, 0, NULL, NULL, NULL, 'Synthetic link', 'valueUrl', 'https://example.org/result');
DELETE FROM questionnaire_repository WHERE id BETWEEN 9801 AND 9809;
INSERT INTO questionnaire_repository (id, questionnaire_id, provider, version, created_date, modified_date, name, type, active, status, source_url, code, code_display, questionnaire)
VALUES
  (9801, 'synthetic-survey', 9601, 2, '2025-04-01 09:00:00', '2025-04-02 09:00:00', 'Synthetic Survey', 'Questionnaire', 1, 'active', 'http://example.org/Questionnaire/syn', 'SYN-1', 'Synthetic code', '{"resourceType":"Questionnaire","status":"active","title":"Synthetic Survey","item":[{"linkId":"1","text":"First","type":"string","answerOption":"","initial":"not json"},{"linkId":"2","text":"Group","type":"group","item":[{"linkId":"2.1","text":"Nested","type":"boolean"}]}]}'),
  (9802, 'synthetic-broken', 9601, 1, '2025-04-03 09:00:00', '2025-04-03 09:00:00', 'Synthetic Broken', 'Questionnaire', 1, 'active', NULL, NULL, NULL, 'not json'),
  (9803, 'synthetic-retired', 9601, 1, '2025-04-04 09:00:00', '2025-04-04 09:00:00', 'Synthetic Retired', 'Questionnaire', 0, 'retired', NULL, 'SYN-3', NULL, '{"resourceType":"Questionnaire","status":"retired","title":"Synthetic Retired"}');
DELETE FROM questionnaire_response WHERE id BETWEEN 9801 AND 9809;
DELETE FROM form_questionnaire_assessments WHERE id BETWEEN 9801 AND 9809;
DELETE FROM forms WHERE id = 9771;
INSERT INTO questionnaire_response (id, response_id, questionnaire_foreign_id, questionnaire_id, questionnaire_name, patient_id, creator_user_id, create_time, last_updated, version, status, questionnaire_response)
VALUES
  (9801, 'resp-9801', 9801, 'synthetic-survey', 'Synthetic Survey', 9801, 9601, '2025-05-01 10:00:00', '2025-05-01 10:30:00', 2, 'completed', '{"resourceType":"QuestionnaireResponse","status":"completed","item":[{"linkId":"1","text":"First","answer":[{"valueString":"yes"}]}]}'),
  (9802, 'resp-9802', NULL, '', NULL, 9801, NULL, '2025-05-02 10:00:00', '2025-05-02 10:00:00', 1, 'incomplete', '{"resourceType":"QuestionnaireResponse","status":"in-progress","source":{"reference":"RelatedPerson/00000000-0000-4700-8000-000000009801"}}'),
  (9803, 'resp-9803', NULL, NULL, NULL, 9802, NULL, '2025-05-03 10:00:00', '2025-05-03 10:00:00', 1, 'entered-in-error', 'not json');
INSERT INTO form_questionnaire_assessments (id, date, response_id, pid)
VALUES (9801, '2025-05-01 10:00:00', 'resp-9801', 9801);
INSERT INTO forms (id, date, encounter, form_name, form_id, pid, formdir, deleted)
VALUES (9771, '2025-05-01 10:00:00', 98011, 'Questionnaire', 9801, 9801, 'questionnaire_assessments', 0);
DELETE FROM patient_history WHERE pid BETWEEN 9801 AND 9809;
-- Persons related to the fixture patients, as RelatedPerson write cases add them.
DELETE FROM contact_telecom WHERE contact_id IN (SELECT id FROM contact WHERE foreign_table_name = 'person' AND foreign_id IN (SELECT target_id FROM contact_relation WHERE target_table = 'person' AND contact_id IN (SELECT id FROM contact WHERE foreign_table_name = 'patient_data' AND foreign_id BETWEEN 9801 AND 9809)));
DELETE FROM contact_address WHERE contact_id IN (SELECT id FROM contact WHERE foreign_table_name = 'person' AND foreign_id IN (SELECT target_id FROM contact_relation WHERE target_table = 'person' AND contact_id IN (SELECT id FROM contact WHERE foreign_table_name = 'patient_data' AND foreign_id BETWEEN 9801 AND 9809)));
DELETE FROM contact WHERE foreign_table_name = 'person' AND foreign_id IN (SELECT target_id FROM contact_relation WHERE target_table = 'person' AND contact_id IN (SELECT id FROM contact WHERE foreign_table_name = 'patient_data' AND foreign_id BETWEEN 9801 AND 9809));
DELETE FROM person WHERE id IN (SELECT target_id FROM contact_relation WHERE target_table = 'person' AND contact_id IN (SELECT id FROM contact WHERE foreign_table_name = 'patient_data' AND foreign_id BETWEEN 9801 AND 9809));
DELETE FROM contact_relation WHERE contact_id IN (SELECT id FROM contact WHERE foreign_table_name = 'patient_data' AND foreign_id BETWEEN 9801 AND 9809);
-- Reset address links from previous writes to this synthetic patient.
DELETE FROM contact_address WHERE contact_id IN (SELECT id FROM contact WHERE foreign_table_name = 'patient_data' AND foreign_id = 9801);
DELETE FROM contact WHERE foreign_table_name = 'patient_data' AND foreign_id = 9801;
DELETE FROM contact_address WHERE contact_id BETWEEN 9801 AND 9809;
DELETE FROM contact_telecom WHERE contact_id BETWEEN 9801 AND 9809;
DELETE FROM contact_relation WHERE contact_id BETWEEN 9801 AND 9809;
DELETE FROM person WHERE id BETWEEN 9801 AND 9809;
DELETE FROM contact WHERE id BETWEEN 9801 AND 9809;
DELETE FROM addresses WHERE id BETWEEN 9801 AND 9809;
DELETE FROM patient_data WHERE pid BETWEEN 9801 AND 9809;
INSERT INTO patient_data (id, pid, pubpid, title, fname, lname, mname, DOB, sex, street, city, state, postal_code, country_code, ss, phone_home, phone_cell, email, providerID, date, regdate, status, suffix, county, street_line_2)
VALUES
  (9801, 9801, 'G9801', 'Ms.', 'Alice', 'Goldpat', 'Q', '1980-02-03', 'Female', '1 Gold St', 'Lakeside', 'CA', '90210', 'US', '111-22-3333', '555-0101', '555-0111', 'alice@example.org', 9601, '2026-01-02 03:04:05', '2026-01-02 03:04:05', 'married', '', 'Orange', 'Unit 4'),
  (9802, 9802, 'G9802', 'Mr.', 'Bob', 'Goldpat Jr.', '', '1975-06-07', 'Male', '2 Gold St', 'Lakeside', 'CA', '90210', 'US', '', '555-0102', '', '', 9604, '2026-01-03 03:04:05', NULL, '', NULL, '', NULL),
  (9803, 9803, 'G9803', '', 'Carol', 'goldpat', '', NULL, 'Female', '', 'LAKESIDE', 'California', '', '', '', '', '', '', NULL, '2026-01-04 03:04:05', NULL, '', 'MD', '', NULL),
  (9804, 9804, 'G9804', '', 'Dan', 'Ivanova', '', '1990-10-11', 'Male', '', 'Elsewhere', 'NY', '10001', 'CA', '', '', '', '', NULL, '2026-01-05 03:04:05', NULL, '', NULL, '', NULL),
  (9805, 9805, 'G9805', '', 'Eve', 'Goldpat_x', '', '2001-01-01', 'Female', '', 'Lake%side', 'CA', '', '', '', '', '', '', NULL, '2026-01-06 03:04:05', NULL, '', NULL, '', NULL);
INSERT INTO patient_history (id, pid, date, history_type_key, previous_name_prefix, previous_name_first, previous_name_middle, previous_name_last, previous_name_suffix, previous_name_enddate, created_by)
VALUES
  (9801, 9801, '2026-01-02 03:04:05', 'name_history', 'Ms.', 'Alice', '', 'Oldname', '', '2020-05-06', 1),
  (9802, 9801, '2026-01-02 03:04:05', 'name_history', NULL, 'Alicia', 'B', 'O''Older', 'Sr', NULL, NULL),
  (9803, 9801, '2026-01-02 03:04:05', 'care_team_history', NULL, NULL, NULL, NULL, NULL, NULL, NULL);
INSERT INTO contact (id, foreign_table_name, foreign_id) VALUES (9801, 'patient_data', 9801), (9802, 'users', 9802);
INSERT INTO addresses (id, line1, line2, city, state, zip, country, district) VALUES
  (9801, '2 Second St', 'Apt 1', 'Hilltop', 'CA', '90211', 'US', 'North'),
  (9802, '3 Third St', NULL, 'Vale', NULL, NULL, NULL, NULL);
INSERT INTO contact_address (id, contact_id, address_id, priority, type, status, is_primary, period_start, period_end, created_date) VALUES
  (9801, 9801, 9801, 1, 'home', 'A', 'N', '2021-01-01 00:00:00', '2022-01-01 00:00:00', '2021-01-01 00:00:00'),
  (9802, 9801, 9802, 2, 'postal', 'A', 'Y', NULL, NULL, '2022-01-01 00:00:00'),
  (9803, 9801, 9802, 3, 'home', 'I', 'N', '2020-01-01 00:00:00', NULL, '2020-01-01 00:00:00'),
  (9804, 9802, 9801, 1, 'home', 'A', 'N', '2020-01-01 00:00:00', NULL, '2020-01-01 00:00:00');
DELETE FROM forms WHERE pid BETWEEN 9801 AND 9809;
DELETE FROM form_encounter WHERE pid BETWEEN 9801 AND 9809;
INSERT INTO form_encounter (id, pid, encounter, date, reason, facility, facility_id, billing_facility, pc_catid, provider_id, referring_provider_id, ordering_provider_id, supervisor_id, class_code, discharge_disposition, sensitivity, onset_date, last_update, pos_code, external_id, last_stmt_date, stmt_count, invoice_refno, referral_source)
VALUES
  (9801, 9801, 98011, '2025-01-02 10:00:00', 'Checkup', 'Your Clinic Name Here', 3, 3, 5, 9601, 9604, 0, 0, 'AMB', 'home', 'normal', '2024-12-30 00:00:00', '2025-01-02 11:00:00', 11, 'X1', '2025-03-01', 2, 'INV1', 'Friend'),
  (9802, 9801, 98012, '2025-02-03 09:00:00', 'Follow up', '', 9999, 0, 10, 9604, 9601, 9601, 9601, 'IMP', NULL, NULL, NULL, '2025-02-03 09:30:00', NULL, NULL, NULL, 0, '', ''),
  (9803, 9803, 98031, '2025-03-04 08:00:00', NULL, NULL, 3, 0, 999, 0, 0, 0, 0, 'XYZ', 'nope', NULL, NULL, '2025-03-04 08:30:00', NULL, NULL, NULL, 0, '', '');
DELETE FROM form_soap WHERE pid BETWEEN 9801 AND 9809;
INSERT INTO form_soap (id, date, pid, groupname, authorized, activity, subjective, objective, assessment, plan)
VALUES
  (9801, '2025-01-02 10:30:00', 9801, 'Default', 1, 1, 'Feels fine', 'Looks fine', 'Fine', 'Rest'),
  (9802, '2025-02-03 09:30:00', 9801, NULL, 0, 0, NULL, '', 'x', NULL);
INSERT INTO forms (id, date, encounter, form_name, form_id, pid, groupname, authorized, deleted, formdir)
VALUES
  (9801, '2025-01-02 10:30:00', 98011, 'SOAP', 9801, 9801, 'Default', 1, 0, 'soap'),
  (9802, '2025-02-03 09:30:00', 98012, 'SOAP', 9802, 9801, 'Default', 1, 0, 'soap');
DELETE FROM form_vital_details WHERE form_id BETWEEN 9801 AND 9809;
DELETE FROM form_vitals WHERE pid BETWEEN 9801 AND 9809;
INSERT INTO form_vitals (id, date, pid, groupname, authorized, activity, bps, bpd, weight, height, temperature, temp_method, pulse, respiration, note, BMI, BMI_status, waist_circ, head_circ, oxygen_saturation, oxygen_flow_rate, external_id, ped_weight_height, ped_bmi, ped_head_circ, inhaled_oxygen_concentration, last_updated)
VALUES
  (9801, '2025-01-02 10:15:00', 9801, 'Default', 1, 1, '120', '80', 150.5, 68, 98.6, 'Oral', 72, 16, 'Calm', 22.9, 'Normal', 32, 0, 98, 0, 'V1', 0, 0, 0, 21, '2025-01-02 10:20:00'),
  (9802, '2025-02-03 09:15:00', 9801, NULL, 0, 0, NULL, NULL, NULL, 0, 0, NULL, 0, 0, NULL, 0, NULL, 0, 0, 0, 0, NULL, 0, 0, 0, 0, '2025-02-03 09:20:00'),
  (9803, '2025-01-02 11:15:00', 9801, NULL, 0, 1, '130', '85', 151, 68, 0, NULL, 70, 0, 'Later', 0, NULL, 0, 0, 0, 0, NULL, 0, 0, 0, 0, '2025-01-02 11:20:00'),
  (9804, '2025-01-02 12:15:00', 9801, NULL, 0, 1, '140', '90', 0, 0, 0, NULL, 0, 0, 'Deleted', 0, NULL, 0, 0, 0, 0, NULL, 0, 0, 0, 0, '2025-01-02 12:20:00');
INSERT INTO form_vital_details (id, form_id, vitals_column, interpretation_list_id, interpretation_option_id, interpretation_codes, interpretation_title, reason_code, reason_description, reason_status)
VALUES
  (9801, 9801, 'bps', 'observation_interpretation', 'H', 'H', 'High', NULL, NULL, NULL),
  (9802, 9801, 'pulse', NULL, NULL, NULL, NULL, 'SNOMED-CT:1', 'Checked', 'completed');
INSERT INTO forms (id, date, encounter, form_name, form_id, pid, groupname, authorized, deleted, formdir)
VALUES
  (9803, '2025-01-02 10:15:00', 98011, 'Vitals', 9801, 9801, 'Default', 1, 0, 'vitals'),
  (9804, '2025-02-03 09:15:00', 98012, 'Vitals', 9802, 9801, 'Default', 1, 0, 'vitals'),
  (9805, '2025-01-02 11:15:00', 98011, 'Vitals', 9803, 9801, 'Default', 1, 0, 'vitals'),
  (9806, '2025-01-02 12:15:00', 98011, 'Vitals', 9804, 9801, 'Default', 1, 1, 'vitals');
DELETE FROM issue_encounter WHERE pid BETWEEN 9801 AND 9809;
DELETE FROM lists WHERE pid BETWEEN 9801 AND 9809;
-- Synthetic rows with type spelling that differs only in case.
INSERT INTO lists (id, pid, date, type, title, activity, modifydate) VALUES
  (9799, 9801, '2025-01-01 10:00:00', 'MEDICAL_PROBLEM', 'Synthetic mixed problem', 1, '2025-01-01 10:00:00'),
  (9810, 9801, '2025-01-01 10:00:00', 'ALLERGY', 'Synthetic mixed allergy', 1, '2025-01-01 10:00:00');
INSERT INTO lists (id, date, type, title, begdate, enddate, diagnosis, activity, comments, pid, groupname, verification, modifydate, external_id)
VALUES
  (9801, '2025-01-02 10:00:00', 'medical_problem', 'Dermatochalasis', '2010-10-13 00:00:00', NULL, 'ICD10:H02.839', 1, 'Upper lids', 9801, 'Default', 'confirmed', '2025-01-02 10:05:00', 'M1'),
  (9802, '2025-01-03 10:00:00', 'medical_problem', 'Two codes', '2011-01-01 00:00:00', '2012-02-02 00:00:00', 'ICD10:E11.9;SNOMED-CT:44054006', 0, NULL, 9801, NULL, '', '2025-01-03 10:05:00', NULL),
  (9803, '2025-01-04 10:00:00', 'allergy', 'Peanuts', '2012-01-01 00:00:00', NULL, '', 1, NULL, 9801, NULL, '', '2025-01-04 10:05:00', NULL),
  (9804, '2025-01-05 10:00:00', 'medical_problem', 'Carol problem', NULL, NULL, '', 1, NULL, 9803, NULL, 'unconfirmed', '2025-01-05 10:05:00', NULL);
INSERT INTO lists (id, date, type, title, begdate, enddate, diagnosis, activity, comments, pid, groupname, verification, reaction, modifydate)
VALUES
  (9805, '2025-01-06 10:00:00', 'allergy', 'Penicillin', '2015-05-05 00:00:00', NULL, 'SNOMED-CT:91936005', 1, 'Rash', 9801, 'Default', 'confirmed', 'hives', '2025-01-06 10:05:00'),
  (9806, '2025-01-07 10:00:00', 'allergy', 'Latex', NULL, '2016-06-06 00:00:00', '', 0, NULL, 9803, NULL, 'unconfirmed', 'sneezing', '2025-01-07 10:05:00'),
  (9807, '2025-01-08 10:00:00', 'allergy', 'Dust', NULL, NULL, '', 1, NULL, 9805, NULL, '', '', '2025-01-08 10:05:00');
INSERT INTO lists (id, date, type, title, begdate, enddate, diagnosis, activity, comments, pid, modifydate)
VALUES
  (9811, '2025-02-01 10:00:00', 'medication', 'Metformin', '2019-01-01 00:00:00', NULL, 'RXCUI:860975', 1, 'Daily', 9801, '2025-02-01 10:05:00'),
  (9812, '2025-02-02 10:00:00', 'medication', 'Lisinopril', NULL, '2021-01-01 08:30:00', '', 0, NULL, 9801, '2025-02-02 10:05:00'),
  (9813, '2025-02-03 10:00:00', 'surgery', 'Appendectomy', '2000-05-05 00:00:00', NULL, NULL, 1, NULL, 9801, '2025-02-03 10:05:00'),
  (9814, '2025-02-04 10:00:00', 'dental', 'Cavity', NULL, NULL, '', 1, NULL, 9803, '2025-02-04 10:05:00'),
  (9815, '2025-02-05 10:00:00', 'dental', 'Crown', NULL, NULL, '', 1, NULL, 9802, '2025-02-05 10:05:00');
INSERT INTO issue_encounter (id, pid, list_id, encounter, resolved, created_at) VALUES (9801, 9801, 9801, 98011, 0, '2025-01-02 11:00:00'), (9802, 9801, 9801, 98012, 1, '2026-01-03 11:00:00'), (9803, 9801, 9811, 98012, 0, '2026-01-03 11:00:00');
INSERT INTO lists (id, date, type, title, begdate, enddate, diagnosis, activity, comments, pid, subtype, occurrence, modifydate)
VALUES
  (9808, '2025-03-01 09:00:00', 'health_concern', 'Synthetic concern', '2020-01-01 00:00:00', NULL, 'ICD10:Z59.0', 1, 'Synthetic note', 9801, 'sdoh', 2, '2025-03-01 09:05:00'),
  (9809, '2025-03-02 09:00:00', 'health_concern', 'Ended concern', NULL, '2021-01-01 00:00:00', '', 1, NULL, 9803, '', 0, '2025-03-02 09:05:00');
DELETE FROM immunizations WHERE id BETWEEN 9801 AND 9899 OR patient_id BETWEEN 9801 AND 9809;
DELETE FROM codes WHERE id BETWEEN 9801 AND 9809;
INSERT INTO codes (id, code_text, code, code_type) VALUES (9801, 'Synthetic vaccine', '9801', 100);
INSERT INTO immunizations (id, patient_id, administered_date, cvx_code, manufacturer, lot_number, administered_by_id, administered_by, education_date, note, create_date, update_date, amount_administered, amount_administered_unit, expiration_date, route, administration_site, added_erroneously, completion_status, information_source, refusal_reason, reason_code, encounter_id)
VALUES
  (9801, 9801, '2025-04-01 10:00:00', '9801', 'Acme', 'LOT1', 9601, NULL, '2025-04-01', 'First dose', '2025-04-01 10:05:00', '2025-04-01 10:10:00', 0.5, '9', '2027-01-31', 'intramuscular', 'left_arm', 0, 'Completed', 'new_immunization_record', NULL, NULL, 98011),
  (9802, 9801, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, '2025-04-02 10:10:00', NULL, NULL, NULL, NULL, NULL, 1, 'Refused', 'other_provider', 'patient_decision', '', NULL),
  (9803, 9803, '2025-04-03 00:00:00', '99999', '', '', NULL, 'A Nurse', NULL, '', '2025-04-03 10:05:00', '2025-04-03 10:10:00', 0.1, '1', NULL, '', 'nowhere', 0, '', NULL, '', NULL, 999999),
  (9804, 9809, '2025-04-04 10:00:00', '9801', NULL, NULL, NULL, NULL, NULL, NULL, '2025-04-04 10:05:00', '2025-04-04 10:10:00', 2, NULL, NULL, NULL, NULL, 0, NULL, 'new_immunization_record', NULL, NULL, NULL);
DELETE FROM drugs WHERE drug_id BETWEEN 9801 AND 9899;
DELETE FROM drug_inventory WHERE drug_id BETWEEN 9801 AND 9899;
DELETE FROM prescriptions WHERE id > 9800;
DELETE FROM lists_medication WHERE id > 9800;
INSERT INTO drugs (drug_id, name, ndc_number, form, size, unit, route, related_code, active, drug_code, date_created, last_updated)
VALUES
  (9801, 'Synthetic Aspirin', '00000-0001', '1', '81', '1', '1', '', 1, '9801', '2025-05-01 10:00:00', '2025-05-01 10:05:00'),
  (9802, 'Synthetic Statin', '', '0', '', '0', '0', 'CPT4:99213', 1, 'RXCUI:9802', '2025-05-02 10:00:00', '2025-05-02 10:05:00'),
  (9803, 'Synthetic Inhaler', '', '0', '', '0', '0', '', 1, NULL, '2025-05-03 10:00:00', '2025-05-03 10:05:00'),
  (9804, 'Synthetic Retired', '', '0', '', '0', '0', '', 0, '', '2025-05-04 10:00:00', '2025-05-04 10:05:00');
INSERT INTO drug_inventory (inventory_id, drug_id, lot_number, expiration, manufacturer)
VALUES (9801, 9801, 'A1', '2027-01-31', 'Acme'), (9802, 9801, 'A2', NULL, NULL), (9803, 9802, 'S1', '2026-06-30', 'Globex');
INSERT INTO prescriptions (id, patient_id, drug_id, rxnorm_drugcode, txdate, usage_category_title, request_intent_title)
VALUES (9801, 9801, 9802, '', '2025-05-05', '', ''), (9802, 9801, 9803, '860975', '2025-05-06', '', '');
INSERT INTO prescriptions (id, patient_id, date_added, date_modified, provider_id, encounter, start_date, drug, drug_id, rxnorm_drugcode, dosage, quantity, size, unit, route, note, active, end_date, txdate, usage_category, usage_category_title, request_intent, request_intent_title, drug_dosage_instructions, diagnosis)
VALUES
  (9803, 9801, '2025-06-01 10:00:00', '2025-06-01 10:05:00', 9601, 98011, '2025-06-01', 'Synthetic Full', 0, '860975', '1', '30', '500', 1, '1', 'Take daily', 1, NULL, '2025-06-01', 'community', 'Home/Community', 'plan', 'Plan', 'With food', 'ICD10:E11.9'),
  (9804, 9801, '2025-06-02 10:00:00', NULL, 9604, 999999, NULL, 'Synthetic Stopped', 0, NULL, NULL, NULL, NULL, NULL, NULL, NULL, 0, '2025-07-01', '2025-06-02', NULL, '', NULL, '', NULL, NULL),
  (9805, 9803, '2025-06-03 10:00:00', '2025-06-03 10:05:00', NULL, NULL, NULL, 'Synthetic Done', 0, '', '2', '1', '', 0, '', '', 1, '2025-07-02', '2025-06-03', 'inpatient', 'Inpatient', 'order', 'Order', '', ''),
  (9806, 9809, '2025-06-04 10:00:00', NULL, NULL, NULL, NULL, 'Synthetic Orphan', 0, NULL, NULL, NULL, NULL, NULL, NULL, NULL, 1, NULL, '2025-06-04', NULL, '', NULL, '', NULL, NULL);
INSERT INTO lists_medication (id, list_id, drug_dosage_instructions, usage_category, usage_category_title, request_intent, request_intent_title, medication_adherence_information_source, medication_adherence, medication_adherence_date_asserted, prescription_id, is_primary_record, reporting_source_record_id)
VALUES
  (9801, 9811, 'One at night', 'outpatient', 'Outpatient', 'order', 'Order', 'patient', 'compliance', '2025-02-01 00:00:00', NULL, 0, 9601),
  (9802, 9800, '', NULL, '', NULL, '', 'compliance', 'non_compliance', NULL, 9805, 1, NULL);
DELETE FROM openemr_postcalendar_events WHERE pc_eid BETWEEN 9801 AND 9899 OR pc_pid = '9805';
INSERT INTO openemr_postcalendar_events (pc_eid, pc_catid, pc_multiple, pc_aid, pc_pid, pc_title, pc_time, pc_hometext, pc_informant, pc_eventDate, pc_duration, pc_startTime, pc_endTime, pc_website, pc_eventstatus, pc_sharing, pc_apptstatus, pc_facility, pc_billing_location, pc_room)
VALUES
  (9801, 5, 0, '9601', '9801', 'Office Visit', '2025-03-01 08:00:00', 'Checkup', '1', '2025-03-10', 900, '09:00:00', '09:15:00', NULL, 1, 1, '-', 3, 3, 'Room 1'),
  (9802, 10, 0, '', '09801', 'Follow Up', '2025-03-02 08:00:00', '', '1', '2025-03-11', 1800, '10:30:00', '11:00:00', 'https://example.org', 1, 1, '@', 0, 0, ''),
  (9803, 5, 0, '9604', '9803', 'Carol', NULL, NULL, NULL, '2025-03-12', 0, NULL, NULL, NULL, 0, 0, '-', 9701, 3, ''),
  (9804, 5, 0, NULL, '9809', 'Nobody', NULL, NULL, NULL, '2025-03-13', 0, NULL, NULL, NULL, 0, 0, '-', 3, 3, '');
DELETE FROM procedure_providers WHERE ppid > 9800;
INSERT INTO procedure_providers (ppid, name, npi, lab_director, date_created, last_updated)
VALUES (9801, 'Synthetic Reference Lab', '1700000003', 9601, '2025-06-01 08:00:00', '2025-06-01 08:00:00');
DELETE FROM procedure_type WHERE procedure_type_id > 9800;
INSERT INTO procedure_type (procedure_type_id, parent, name, lab_id, procedure_code, procedure_type, standard_code)
VALUES (9801, 0, 'Synthetic lipid panel', 9801, '24331-1', 'ord', '24331-1');
DELETE FROM procedure_result WHERE procedure_result_id > 9800;
DELETE FROM procedure_report WHERE procedure_report_id > 9800;
DELETE FROM procedure_order_code WHERE procedure_order_id > 9800;
DELETE FROM procedure_order WHERE procedure_order_id > 9800;
INSERT INTO procedure_order (procedure_order_id, provider_id, patient_id, encounter_id, date_collected, date_ordered, order_priority, order_status, patient_instructions, activity, control_id, lab_id, clinical_hx, order_diagnosis)
VALUES
  (9801, 9601, 9801, 98011, '2025-06-10 09:30:00', '2025-06-10 09:00:00', 'routine', 'complete', 'Fast before the draw', 1, 'SYN-1', 9801, 'Synthetic history', 'ICD10:E11.9;ICD10:I10'),
  (9802, 0, 9803, 0, NULL, NULL, '', '', NULL, 1, '', 0, '', ''),
  (9803, 9601, 9801, 98011, NULL, '2025-06-12 09:00:00', 'routine', 'canceled', NULL, 0, '', 9801, '', ''),
  (9804, 999999, 9809, 999999, NULL, '2025-06-11 09:00:00', 'high', 'pending', '', 1, '0', 999999, '', NULL),
  (9805, 9601, 9801, 0, NULL, '2025-06-09 09:00:00', 'routine', 'pending', '', 1, '', 9801, '', 'ICD10:I10');
INSERT INTO procedure_order_code (procedure_order_id, procedure_order_seq, procedure_code, procedure_name, diagnoses, procedure_order_title)
VALUES
  (9801, 1, '24323-8', 'Synthetic metabolic panel', 'ICD10:E11.9;ICD10:I10', 'laboratory_test'),
  (9801, 2, '57021-8', 'Synthetic blood count', NULL, NULL),
  (9804, 1, '', '', '', ''),
  (9805, 1, '24331-1', 'Synthetic lipid panel', '', 'laboratory_test');
INSERT INTO procedure_report (procedure_report_id, procedure_order_id, procedure_order_seq, date_collected, date_report, report_status, report_notes)
VALUES
  (9801, 9801, 1, '2025-06-10 09:30:00', '2025-06-10 15:00:00', 'final', 'Synthetic note'),
  (9802, 9801, 2, NULL, NULL, '', NULL),
  (9805, 9805, 1, NULL, '2025-06-09 15:00:00', 'prelim', '');
INSERT INTO procedure_result (procedure_result_id, procedure_report_id, result_code, result_text, date, facility, units, result, abnormal, comments, result_status)
VALUES
  (9801, 9801, '2345-7', 'Glucose', '2025-06-10 14:00:00', 'Synthetic Lab', 'mg/dL', '180', 'high', 'Synthetic comment', 'final'),
  (9802, 9801, '2160-0', 'Creatinine', NULL, '', '', 'DNR', '', NULL, '');
DELETE FROM addresses WHERE foreign_id IN (SELECT id FROM insurance_companies WHERE id > 9850 OR name LIKE 'Posted%');
DELETE FROM phone_numbers WHERE foreign_id IN (SELECT id FROM insurance_companies WHERE id > 9850 OR name LIKE 'Posted%');
DELETE FROM insurance_companies WHERE id > 9850 OR name LIKE 'Posted%';
DELETE FROM addresses WHERE id > 9850;
DELETE FROM phone_numbers WHERE id > 9850;
DELETE FROM x12_partners WHERE id > 9850;
INSERT INTO x12_partners (id, name) VALUES (9851, 'Synthetic Clearinghouse');
INSERT INTO insurance_companies (id, name, attn, cms_id, ins_type_code, x12_receiver_id, x12_default_partner_id, alt_cms_id, inactive, cqm_sop, date_created, last_updated)
VALUES
  (9851, 'Synthetic Mutual', 'Claims', 'SYN01', 2, 'RCV1', 9851, 'ALT01', 0, 1, '2025-07-01 08:00:00', '2025-07-01 08:05:00'),
  (9852, 'Synthetic Bare', NULL, NULL, NULL, NULL, NULL, NULL, 1, NULL, '2025-07-02 08:00:00', '2025-07-02 08:05:00'),
  (9853, 'Example Health', '', 'syn01', 3, '', 0, '', 0, NULL, '2025-07-03 08:00:00', '2025-07-03 08:05:00');
INSERT INTO addresses (id, line1, line2, city, state, zip, plus_four, country, foreign_id)
VALUES
  (9851, '10 Payer Way', 'Suite 2', 'Lakeside', 'CA', '90210', '1234', 'US', 9851),
  (9853, '11 Payer Way', NULL, 'Vale', 'NY', NULL, NULL, NULL, 9853);
INSERT INTO phone_numbers (id, country_code, area_code, prefix, number, type, foreign_id)
VALUES (9851, '+1', '555', '010', '0200', 2, 9851), (9852, NULL, NULL, NULL, '0201', 5, 9851), (9853, '+1', '555', '010', '0202', 1, 9853);
DELETE FROM categories_to_documents WHERE document_id IN (SELECT id FROM documents WHERE id > 9800 OR foreign_id BETWEEN 9801 AND 9809);
DELETE FROM documents WHERE id > 9800 OR foreign_id BETWEEN 9801 AND 9809;
INSERT INTO documents (id, type, size, date, url, mimetype, owner, revision, foreign_id, docdate, hash, name, path_depth, deleted)
VALUES
  (9801, 'file_url', 20, '2025-08-01 09:00:00', 'file:///golden/documents/9801/gold-9801', 'text/plain', 1, '2025-08-01 09:00:00', 9801, '2025-08-01', 'synthetic-hash-9801', 'gold-note.txt', 1, 0),
  (9802, 'file_url', 20, '2025-08-02 09:00:00', 'file:///golden/documents/9801/gold-9802', 'application/pdf', 1, '2025-08-02 09:00:00', 9801, '2025-08-02', 'synthetic-hash-9802', 'gold card.pdf', 1, 0),
  (9803, 'file_url', 20, '2025-08-03 09:00:00', 'file:///golden/documents/9801/gold-9803', 'text/plain', 1, '2025-08-03 09:00:00', 9801, '2025-08-03', 'synthetic-hash-9803', 'gold-deleted.txt', 1, 1),
  (9804, 'file_url', 20, '2025-08-04 09:00:00', 'file:///golden/documents/9801/gold-9804', 'text/plain', 1, '2025-08-04 09:00:00', 9801, '2025-08-04', 'synthetic-hash-9804', 'gold-missing.txt', 1, 0),
  (9805, 'file_url', 20, '2025-08-05 09:00:00', 'file:///golden/documents/9802/gold-9805', 'text/plain', 1, '2025-08-05 09:00:00', 9802, '2025-08-05', 'synthetic-hash-9805', 'gold-other.txt', 1, 0),
  (9806, 'file_url', 20, '2025-08-06 09:00:00', 'file:///golden/documents/9801/gold-9806', '', 1, '2025-08-06 09:00:00', 9801, '2025-08-06', 'synthetic-hash-9806', 'gold-résumé 100%.txt', 1, 0),
  (9807, 'file_url', 20, '2025-08-07 09:00:00', 'file:///golden/documents/9801/gold-9807', NULL, 1, '2025-08-07 09:00:00', 9801, '2025-08-07', 'synthetic-hash-9807', NULL, 1, 0),
  (9808, 'file_url', 20, '2025-08-08 09:00:00', 'file:///golden/documents/9801/gold-9808', 'application/json', 1, '2025-08-08 09:00:00', 9801, '2025-08-08', 'synthetic-hash-9808', 'gold-export.json', 1, 0);
INSERT INTO categories_to_documents (category_id, document_id)
VALUES (2, 9801), (5, 9802), (2, 9803), (2, 9804), (2, 9805), (3, 9806), (30, 9808);
-- Employers (the patient employer route).
DELETE FROM employer_data WHERE id > 9800 OR pid BETWEEN 9801 AND 9809;
INSERT INTO employer_data (id, name, street, street_line_2, postal_code, city, state, country, date, pid, start_date, end_date, occupation, industry, created_by)
VALUES
  (9801, 'Gold Works', '3 Mint Rd', 'Floor 2', '90210', 'Lakeside', 'CA', 'US', '2025-01-02 03:04:05', 9801, '2020-03-01 00:00:00', NULL, '23-1011.00', '541110', 9601),
  (9802, 'Old Gold 50% Ltd', '', NULL, '', '', '', '', '2024-01-02 03:04:05', 9801, '2018-01-15 12:30:00', '2020-02-28 00:00:00', '', NULL, NULL),
  (9803, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, 9801, NULL, NULL, 'no-such', 'no-such', 999999),
  (9804, 'Other Employer', NULL, NULL, NULL, NULL, NULL, NULL, '2025-01-02 03:04:05', 9802, '2021-01-01 00:00:00', NULL, '29-1141.00', '236220', 9604);
-- Insurance policies (the patient insurance routes).
DELETE FROM insurance_data WHERE id > 9800 OR pid BETWEEN 9801 AND 9809;
INSERT INTO insurance_data (id, type, provider, plan_name, policy_number, group_number, subscriber_lname, subscriber_mname, subscriber_fname, subscriber_relationship, subscriber_ss, subscriber_DOB, subscriber_street, subscriber_postal_code, subscriber_city, subscriber_state, subscriber_country, subscriber_phone, subscriber_employer, subscriber_employer_street, subscriber_employer_postal_code, subscriber_employer_state, subscriber_employer_country, subscriber_employer_city, copay, date, date_end, subscriber_sex, accept_assignment, policy_type, pid)
VALUES
  (9801, 'primary', '9851', 'Gold Plan', 'PN-100', 'GR-100', 'Goldpat', 'Q', 'Alice', 'self', '111-22-3333', '1980-02-03', '1 Gold St', '90210', 'Lakeside', 'CA', 'USA', '555-0101', 'Gold Works', '3 Mint Rd', '90210', 'CA', 'USA', 'Lakeside', '20', '2024-01-01', NULL, 'Female', 'TRUE', '', 9801),
  (9802, 'primary', '9851', 'Old 50% Plan', 'pn-100', 'GR-200', 'Goldpat', 'Q', 'Alice', 'self', '111-22-3333', '1980-02-03', '1 Gold St', '90210', 'Lakeside', 'CA', 'USA', '555-0101', 'Gold Works', '3 Mint Rd', '90210', 'CA', 'USA', 'Lakeside', '20', '2020-01-01', '2023-12-31', 'Female', 'TRUE', '12', 9801),
  (9803, 'secondary', '9852', '', '', '', '', '', '', '', '', NULL, '', '', '', '', '', '', '', '', '', '', '', '', '', '2022-01-01', NULL, '', 'FALSE', '', 9801),
  (9804, 'secondary', '9853', 'Second Plan', 'PN-400', 'GR-100', 'Goldpat', 'Q', 'Alice', 'self', '111-22-3333', '1980-02-03', '1 Gold St', '90210', 'Lakeside', 'CA', 'USA', '555-0101', 'Gold Works', '3 Mint Rd', '90210', 'CA', 'USA', 'Lakeside', '20', '2021-01-01', '2090-12-31', 'Female', 'TRUE', '', 9801),
  (9805, 'tertiary', '999999', NULL, 'PN-100', 'GR-100', 'Goldpat', 'Q', 'Alice', 'self', '111-22-3333', '1980-02-03', '1 Gold St', '90210', 'Lakeside', 'CA', NULL, '555-0101', 'Gold Works', '3 Mint Rd', '90210', 'CA', 'USA', 'Lakeside', '20', NULL, NULL, 'Female', 'TRUE', '', 9801),
  (9806, 'primary', '9851', 'Other Plan', 'PN-100', 'GR-100', 'Other', 'Q', 'Bob', 'other', '999-88-7777', '1980-02-03', '1 Gold St', '90210', 'Lakeside', 'CA', 'USA', '555-0101', 'Gold Works', '3 Mint Rd', '90210', 'CA', 'USA', 'Lakeside', '20', '2024-01-01', '2025-12-31', 'Female', 'TRUE', '', 9802);
-- Charges to reopen (the `$reopen-charges` routes). Ids below 9800 leave
-- the ids other cases are given as they were.
INSERT INTO insurance_data (id, type, provider, date, date_end, pid)
VALUES
  (9791, 'primary', '9851', '2020-01-01', NULL, 9805),
  (9792, 'secondary', '9853', '2020-01-01', NULL, 9805),
  (9793, 'tertiary', '9852', '2025-06-01', '2025-06-30', 9805),
  (9794, 'primary', '9853', '2015-01-01', '2019-12-31', 9805),
  (9795, 'secondary', '9851', '2020-01-01', NULL, 9804);
INSERT INTO form_encounter (id, pid, encounter, date, last_level_billed, last_level_closed, stmt_count, last_stmt_date)
VALUES
  (9791, 9805, 98051, '2025-06-15 09:00:00', 1, 0, 2, '2025-08-01'),
  (9792, 9805, 98052, '2025-07-01 09:00:00', 1, 1, 1, '2025-08-02'),
  (9793, 9805, 98053, '2025-07-02 09:00:00', 1, 0, 0, NULL),
  (9794, 9805, 98054, '2025-07-03 09:00:00', 0, 0, 0, NULL),
  (9795, 9805, 98055, '2019-06-01 09:00:00', 1, 0, 0, NULL),
  (9796, 9805, 98056, '2025-06-20 09:00:00', 3, 2, 0, NULL),
  (9797, 9804, 98041, '2025-06-20 09:00:00', 1, 1, 0, NULL);
DELETE FROM billing WHERE pid BETWEEN 9801 AND 9809;
INSERT INTO billing (id, date, code_type, code, pid, encounter, billed, activity, fee, bill_date)
VALUES
  (9801, '2025-06-15 09:00:00', 'CPT4', '99213', 9805, 98051, 1, 1, 100.00, '2025-07-01 00:00:00'),
  (9802, '2025-06-15 09:00:00', 'COPAY', '10', 9805, 98051, 1, 1, -10.00, NULL),
  (9803, '2025-06-15 09:00:00', 'CPT4', '99214', 9805, 98051, 1, 0, 999.00, '2025-07-01 00:00:00'),
  (9804, '2025-07-01 09:00:00', 'CPT4', '99213', 9805, 98052, 1, 1, 50.00, '2025-07-10 00:00:00'),
  (9805, '2025-07-02 09:00:00', 'CPT4', '99213', 9805, 98053, 1, 1, 40.00, '2025-07-10 00:00:00'),
  (9806, '2025-07-03 09:00:00', 'CPT4', '99213', 9805, 98054, 0, 1, 40.00, NULL),
  (9807, '2019-06-01 09:00:00', 'CPT4', '99213', 9805, 98055, 1, 1, 30.00, '2019-07-01 00:00:00'),
  (9808, '2025-06-20 09:00:00', 'CPT4', '99215', 9805, 98056, 1, 1, 200.00, '2025-07-01 00:00:00'),
  (9809, '2025-06-20 09:00:00', 'CPT4', '99213', 9804, 98041, 1, 1, 70.00, '2025-07-01 00:00:00');
DELETE FROM drug_sales WHERE pid BETWEEN 9801 AND 9809;
INSERT INTO drug_sales (sale_id, drug_id, inventory_id, pid, encounter, sale_date, fee)
VALUES (9801, 9801, 0, 9805, 98052, '2025-07-01', 12.50);
INSERT INTO drug_sales (sale_id, drug_id, inventory_id, prescription_id, pid, encounter, sale_date, quantity, notes, trans_type)
VALUES
  (9791, 9801, 9801, 9803, 9801, 98011, '2025-07-02', 30, 'Synthetic dispense note', 1),
  (9792, 9803, 0, 0, 9801, 0, '2025-07-03', 0, '', 1),
  (9793, 9801, 9801, 0, 9801, 0, '2025-07-04', -5, '', 3),
  (9794, 9802, 0, 9805, 9801, 0, '2025-07-05', 10, '', 1);
UPDATE drug_sales SET pharmacy_supply_type = 'RF' WHERE sale_id = 9791;
DELETE FROM claims WHERE patient_id BETWEEN 9801 AND 9809;
INSERT INTO claims (patient_id, encounter_id, version, payer_id, status)
VALUES
  (9805, 98051, 1, 9853, 2),
  (9805, 98052, 1, 9851, 2),
  (9805, 98055, 1, 9852, 1),
  (9805, 98056, 1, 0, 3);
DELETE FROM ar_activity WHERE pid BETWEEN 9801 AND 9809;
INSERT INTO ar_activity (pid, encounter, sequence_no, code, payer_type, post_time, post_user, session_id, pay_amount, adj_amount, modified_time, follow_up, account_code, deleted)
VALUES
  (9805, 98051, 1, '99213', 1, '2025-07-20 00:00:00', 1, 1, 20.00, 5.00, '2025-07-20 00:00:00', '', '', NULL),
  (9805, 98051, 2, '99213', 1, '2025-07-20 00:00:00', 1, 1, 50.00, 0.00, '2025-07-20 00:00:00', '', '', '2025-07-21 00:00:00'),
  (9805, 98053, 1, '99213', 1, '2025-07-20 00:00:00', 1, 1, 40.00, 0.00, '2025-07-20 00:00:00', '', '', NULL);
-- Patient messages and transactions.
DELETE FROM pnotes WHERE id > 9800 OR pid BETWEEN 9801 AND 9809;
INSERT INTO pnotes (id, date, body, pid, groupname, activity, authorized, title, assigned_to, deleted, message_status)
VALUES
  (9801, '2025-01-02 03:04:05', 'Synthetic note', 9801, 'Default', 1, 1, 'Note', 'gold_prac', 0, 'New'),
  (9802, '2025-01-02 03:04:05', 'Synthetic other note', 9802, 'Default', 1, 1, 'Note', 'gold_prac', 0, 'New');
DELETE FROM lbt_data WHERE form_id IN (SELECT id FROM transactions WHERE id > 9800 OR pid BETWEEN 9801 AND 9809);
DELETE FROM transactions WHERE id > 9800 OR pid BETWEEN 9801 AND 9809;
INSERT INTO transactions (id, date, title, pid, groupname, authorized)
VALUES
  (9801, '2025-01-02 03:04:05', 'LBTref', 9803, 'Default', 1),
  (9802, '2025-01-03 03:04:05', 'LBTptreq', 9803, 'Default', 0),
  (9803, '2025-01-04 03:04:05', 'Bare', 9803, 'Default', 1);
INSERT INTO lbt_data (form_id, field_id, field_value)
VALUES
  (9801, 'body', 'Synthetic referral'),
  (9801, 'refer_date', '2025-01-02'),
  (9801, 'refer_diag', 'ICD10:Z00.00'),
  (9801, 'refer_from', '9601'),
  (9801, 'refer_to', '9602'),
  (9801, 'refer_risk_level', 'low'),
  (9801, 'refer_vitals', '1'),
  (9801, 'refer_authorization', 'AUTH-1'),
  (9801, 'refer_visits', '2'),
  (9801, 'refer_validFrom', '2025-01-02'),
  (9801, 'refer_validThrough', '2025-02-02'),
  (9801, 'reply_date', '2025-01-09'),
  (9802, 'body', 'Synthetic request');
-- Background services: the seeded ones put in a fixed order and, except
-- the email one, not due; and synthetic ones in each state.
DELETE FROM background_services WHERE name LIKE 'synthetic%';
UPDATE background_services SET running = 0, lock_expires_at = NULL, next_run = '2086-01-01 00:00:00';
UPDATE background_services SET sort_order = 101 WHERE name = 'phimail';
UPDATE background_services SET sort_order = 102 WHERE name = 'MedEx';
UPDATE background_services SET sort_order = 103 WHERE name = 'X12_SFTP';
UPDATE background_services SET sort_order = 104 WHERE name = 'X12_SFTP_Receive';
UPDATE background_services SET sort_order = 105 WHERE name = 'UUID_Service';
UPDATE background_services SET sort_order = 106, next_run = '2001-01-01 00:00:00' WHERE name = 'Email_Service';
INSERT INTO background_services (name, title, active, running, next_run, execute_interval, function, sort_order, lock_expires_at)
VALUES
  ('synthetic_broken', 'Synthetic broken', 1, 0, '2001-01-01 00:00:00', 5, 'synthetic_no_function', 201, NULL),
  ('synthetic_off', 'Synthetic off', 0, 0, '2001-01-01 00:00:00', 5, 'synthetic_no_function', 202, NULL),
  ('synthetic_manual', 'Synthetic manual', 1, 0, '2001-01-01 00:00:00', 0, 'synthetic_no_function', 203, NULL),
  ('synthetic_later', 'Synthetic later', 1, 0, '2086-01-01 00:00:00', 5, 'synthetic_no_function', 204, NULL),
  ('synthetic_busy', 'Synthetic busy', 1, 1, '2001-01-01 00:00:00', 5, 'synthetic_no_function', 205, '2086-01-01 00:00:00'),
  ('synthetic_stale', 'Synthetic stale', 1, 1, '2086-01-01 00:00:00', 5, 'synthetic_no_function', 206, '2001-01-01 00:00:00');
DELETE FROM history_data WHERE pid BETWEEN 9801 AND 9809;
INSERT INTO history_data (id, pid, date, tobacco, created_by)
VALUES
  (9801, 9801, '2025-01-01 09:00:00', 'old|currenttobacco||4|', 9601),
  (9802, 9801, '2025-03-01 09:00:00', '20|currenttobacco|2025-03-01|1|20', 9601),
  (9803, 9803, '2025-04-01 09:00:00', '|quittobacco|2020-01-01|3|', 9601),
  (9805, 9805, '2025-05-01 09:00:00', 'smokes a pipe|currenttobacco|||', NULL);
DELETE FROM forms WHERE id IN (9790, 9791);
DELETE FROM form_care_plan WHERE pid BETWEEN 9801 AND 9809;
DELETE FROM form_care_plan WHERE id IN (9871, 9872);
INSERT INTO form_care_plan (id, date, pid, encounter, activity, code, codetext, description, care_plan_type, plan_status, date_end)
VALUES
  (9871, '2025-07-01 10:00:00', 9801, '98011', 1, 'SNOMED-CT:1', 'Walk daily', 'Walk 30 minutes', 'goal', 'active', NULL),
  (9871, '2025-07-01 10:00:00', 9801, '98011', 1, '', '', 'Eat less salt', 'goal', 'active', NULL),
  (9872, '2025-07-02 10:00:00', 9801, '98012', 1, '', '', 'Stop smoking', 'goal', 'revoked', '2026-01-01 00:00:00');
INSERT INTO forms (id, date, encounter, form_name, form_id, pid, groupname, authorized, deleted, formdir)
VALUES
  (9790, '2025-07-01 10:00:00', 98011, 'Care Plan Form', 9871, 9801, 'Default', 1, 0, 'care_plan'),
  (9791, '2025-07-02 10:00:00', 98012, 'Care Plan Form', 9872, 9801, 'Default', 1, 0, 'care_plan');
DELETE FROM forms WHERE id IN (9792, 9793);
DELETE FROM form_care_plan WHERE id IN (9873, 9874);
INSERT INTO form_care_plan (id, date, pid, encounter, activity, code, codetext, description, care_plan_type, plan_status, date_end, reason_code, reason_description, proposed_date)
VALUES
  (9873, '2025-07-01 11:00:00', 9801, '98011', 1, 'RXNORM:1191', 'Aspirin', 'Take  aspirin
with food', 'plan_of_care', 'active', NULL, 'ICD10:I10', 'Hypertension', '2025-07-15 00:00:00'),
  (9873, '2025-07-03 11:00:00', 9801, '98011', 1, 'LOINC:2345-7', 'Glucose check', 'Check <glucose>', 'plan_of_care', 'active', NULL, '', '', NULL),
  (9874, '2025-07-02 11:00:00', 9801, '98012', 1, '', '', 'Physiotherapy', 'plan_of_care', 'revoked', '2025-08-01 00:00:00', '', '', NULL);
INSERT INTO forms (id, date, encounter, form_name, form_id, pid, groupname, authorized, deleted, formdir)
VALUES
  (9792, '2025-07-01 11:00:00', 98011, 'Care Plan Form', 9873, 9801, 'Default', 1, 0, 'care_plan'),
  (9793, '2025-07-02 11:00:00', 98012, 'Care Plan Form', 9874, 9801, 'Default', 1, 0, 'care_plan');
DELETE FROM care_team_member WHERE care_team_id BETWEEN 9801 AND 9809
  OR care_team_id IN (SELECT id FROM care_teams WHERE pid BETWEEN 9801 AND 9809);
DELETE FROM care_teams WHERE id BETWEEN 9801 AND 9809 OR pid BETWEEN 9801 AND 9809;
INSERT INTO care_teams (id, pid, status, team_name, date_updated)
VALUES
  (9801, 9801, 'active', 'Synthetic team', '2025-07-01 09:00:00'),
  (9803, 9803, 'inactive', '', '2025-07-02 09:00:00');
INSERT INTO care_team_member (id, care_team_id, user_id, contact_id, role, facility_id, provider_since, status)
VALUES
  (9801, 9801, 9601, NULL, 'primary_care_provider', 9701, '2024-01-01', 'active'),
  (9802, 9801, 9602, NULL, 'nurse', NULL, NULL, 'inactive'),
  (9803, 9803, 9601, NULL, 'physician', NULL, NULL, 'active');
INSERT INTO contact (id, foreign_table_name, foreign_id)
VALUES (9804, 'person', 9801), (9805, 'person', 9802), (9806, 'person', 9803), (9807, 'patient_data', 9803);
INSERT INTO person (id, title, first_name, middle_name, last_name, gender, birth_date)
VALUES
  (9801, 'Mrs.', 'Synthia', 'Q', 'Relative', 'female', '1955-01-02'),
  (9802, NULL, 'Formerly', NULL, 'Friend', NULL, NULL),
  (9803, NULL, 'Past', NULL, 'Guardian', NULL, NULL),
  (9804, NULL, 'Without', NULL, 'Contact', NULL, NULL);
INSERT INTO contact_relation (id, contact_id, target_table, target_id, active, relationship, end_date, updated_date)
VALUES
  (9801, 9801, 'person', 9801, 1, 'MTH', NULL, '2025-07-01 09:00:00'),
  (9802, 9801, 'person', 9802, 0, 'FRND', NULL, '2025-07-02 09:00:00'),
  (9803, 9801, 'person', 9803, 1, 'legal guardian', '2020-01-01 00:00:00', '2025-07-03 09:00:00'),
  (9804, 9807, 'person', 9804, 1, 'BRO', NULL, '2025-07-04 09:00:00');
INSERT INTO contact_telecom (id, contact_id, value, status)
VALUES
  (9801, 9804, '555-0201', 'A'),
  (9802, 9804, '555-0202', 'I'),
  (9803, 9804, 'synthia@example.org', 'A');
INSERT INTO addresses (id, line1, line2, city, state, zip, country) VALUES
  (9807, '7 Kin Rd', '', 'Lakeside', 'CA', '90210', 'US'),
  (9808, '8 Old Rd', '', 'Elsewhere', 'NY', '10001', '');
INSERT INTO contact_address (id, contact_id, address_id, priority, type, status, period_start, period_end, created_date) VALUES
  (9807, 9804, 9807, 1, 'physical', 'A', '2021-01-01 00:00:00', NULL, '2021-01-01 00:00:00'),
  (9808, 9804, 9808, 2, 'postal', 'A', '2019-01-01 00:00:00', '2022-01-01 00:00:00', '2019-01-01 00:00:00');
INSERT INTO lists (id, date, type, title, begdate, enddate, diagnosis, activity, pid, udi, udi_data, modifydate)
VALUES
  (9795, '2025-08-01 09:00:00', 'medical_device', 'Synthetic pacemaker', '2020-01-01 00:00:00', NULL, 'SNOMED-CT:14106009', 1, 9801,
   '(01)00000000000001(17)300101(10)SYNLOT(21)SYNSERIAL',
   '{"standard_elements":{"di":"00000000000001","companyName":"Synthetic Devices Inc","manufacturingDate":"2019-06-01","expirationDate":"2030-01-01","lotNumber":"SYNLOT","serialNumber":"SYNSERIAL","donationId":"SYNDONOR"}}',
   '2025-08-01 09:05:00'),
  (9796, '2025-08-02 09:00:00', 'medical_device', 'Removed stent', '2015-01-01 00:00:00', '2018-01-01 00:00:00', '', 0, 9801, '', '', '2025-08-02 09:05:00'),
  (9797, '2025-08-03 09:00:00', 'medical_device', 'Typed-in implant', NULL, NULL, '', 1, 9801, '(01)00000000000002', NULL, '2025-08-03 09:05:00'),
  (9798, '2025-08-04 09:00:00', 'medical_device', 'Other patient device', NULL, NULL, '', 1, 9803, '', 'not json', '2025-08-04 09:05:00');
DELETE FROM procedure_specimen WHERE procedure_specimen_id BETWEEN 9801 AND 9809;
INSERT INTO procedure_specimen (procedure_specimen_id, procedure_order_id, procedure_order_seq, specimen_identifier, accession_identifier, specimen_type_code, specimen_type, collection_method_code, collection_method, specimen_location, collected_date, volume_value, volume_unit, condition_code, specimen_condition, comments, updated_at)
VALUES
  (9801, 9801, 1, 'SYN-TUBE-1', 'SYN-ACC-1', '122555007', 'Venous blood specimen', '129300006', 'Puncture', 'Left arm', '2025-06-10 09:30:00', 5.000, 'mL', 'HEM', 'Hemolyzed', 'Synthetic specimen note', '2025-06-10 10:00:00');
INSERT INTO procedure_specimen (procedure_specimen_id, procedure_order_id, procedure_order_seq, specimen_type, collection_date_low, collection_date_high, volume_value, volume_unit, updated_at)
VALUES
  (9802, 9801, 1, 'Urine', '2025-06-09 08:00:00', '2025-06-10 08:00:00', 2.500, 'drops', '2025-06-10 10:00:00');
INSERT INTO procedure_specimen (procedure_specimen_id, procedure_order_id, procedure_order_seq, specimen_type, deleted, updated_at)
VALUES
  (9803, 9801, 1, 'Mislabelled', 1, '2025-06-10 10:00:00'),
  (9804, 9802, 1, '', 0, '2025-06-10 10:00:00');
DELETE FROM form_clinical_notes WHERE id BETWEEN 9801 AND 9809;
DELETE FROM forms WHERE id IN (9784, 9785, 9786, 9787);
INSERT INTO form_clinical_notes (id, form_id, date, pid, encounter, groupname, authorized, activity, code, codetext, description, clinical_notes_category, last_updated)
VALUES
  (9801, 9784, '2025-06-15', 9801, '98011', 'Default', 1, 1, 'LOINC:18748-4', 'Diagnostic imaging study', 'Synthetic radiology note', 'radiology', '2025-06-15 10:00:00'),
  (9802, 9785, '2025-06-16', 9801, '98012', 'Default', 1, 1, '', '', '', 'cardiology', '2025-06-16 10:00:00'),
  (9803, 9786, '2025-06-17', 9801, '98011', 'Default', 1, 1, '', '', 'Synthetic uncategorised note', NULL, '2025-06-17 10:00:00');
INSERT INTO forms (id, date, encounter, form_name, form_id, pid, groupname, authorized, deleted, formdir)
VALUES
  (9784, '2025-06-15 10:00:00', 98011, 'Clinical Notes Form', 9784, 9801, 'Default', 1, 0, 'clinical_notes'),
  (9785, '2025-06-16 10:00:00', 98012, 'Clinical Notes Form', 9785, 9801, 'Default', 1, 0, 'clinical_notes'),
  (9786, '2025-06-17 10:00:00', 98011, 'Clinical Notes Form', 9786, 9801, 'Default', 1, 0, 'clinical_notes');
INSERT INTO form_clinical_notes (id, form_id, date, pid, encounter, groupname, authorized, activity, code, codetext, description, clinical_notes_category, last_updated)
VALUES
  (9804, 9787, '2025-06-18', 9801, '98012', 'Default', 1, 1, 'LOINC:34109-9', 'Evaluation and management note', 'Synthetic progress note', '', '2025-06-18 10:00:00');
INSERT INTO forms (id, date, encounter, form_name, form_id, pid, groupname, authorized, deleted, formdir)
VALUES
  (9787, '2025-06-18 10:00:00', 98012, 'Clinical Notes Form', 9787, 9801, 'Default', 1, 0, 'clinical_notes');
DELETE FROM categories_to_documents WHERE document_id IN (9798, 9799);
DELETE FROM documents WHERE id IN (9798, 9799);
INSERT INTO documents (id, type, size, date, url, mimetype, owner, revision, foreign_id, docdate, hash, name, path_depth, deleted)
VALUES
  (9798, 'file_url', 20, '2025-08-11 09:00:00', 'file:///golden/documents/9801/gold-9801', 'text/plain', 1, '2025-08-11 09:00:00', 9803, '2025-08-11', 'synthetic-hash-9798', 'gold-living-will.txt', 1, 0),
  (9799, 'file_url', 20, '2025-08-12 09:00:00', 'file:///golden/documents/9801/gold-9801', 'text/plain', 1, '2025-08-12 09:00:00', 9803, '2025-08-12', 'synthetic-hash-9799', 'gold-plain.txt', 1, 0);
INSERT INTO categories_to_documents (category_id, document_id)
VALUES (9, 9798), (2, 9799);
DELETE FROM documents WHERE id BETWEEN 9786 AND 9789;
INSERT INTO documents (id, type, size, date, url, mimetype, owner, revision, foreign_id, docdate, hash, name, path_depth, deleted)
VALUES
  (9786, 'file_url', 20, '2025-08-16 09:00:00', 'file:///golden/documents/9805/gold-9786', 'image/jpeg', 1, '2025-08-16 09:00:00', 9805, '2025-08-16', 'synthetic-hash-9786', 'gold-photo.jpg', 1, 0),
  (9787, 'file_url', 20, '2025-08-17 09:00:00', 'file:///golden/documents/9805/gold-9787', 'image/png', 1, '2025-08-17 09:00:00', 9805, '2025-08-17', 'synthetic-hash-9787', 'gold-deleted.png', 1, 1),
  (9788, 'file_url', 20, '2025-08-18 09:00:00', 'file:///golden/documents/9805/gold-9788', 'video/mp4', 1, '2025-08-18 09:00:00', 9805, '2025-08-18', 'synthetic-hash-9788', 'gold-clip.mp4', 1, 0),
  (9789, 'file_url', 20, '2025-08-19 09:00:00', 'file:///golden/documents/0/gold-9789', 'image/jpeg', 1, '2025-08-19 09:00:00', 0, '2025-08-19', 'synthetic-hash-9789', 'gold-unfiled.jpg', 1, 0);
DELETE FROM form_observation WHERE id BETWEEN 9801 AND 9809;
DELETE FROM forms WHERE id IN (9780, 9781, 9782);
INSERT INTO form_observation (id, form_id, date, pid, encounter, groupname, authorized, activity, code, ob_value, ob_unit, description, ob_type, ob_status, parent_observation_id, ob_value_code_description)
VALUES
  (9801, 9780, '2025-09-01 09:00:00', 9801, '98011', 'Default', 1, 1, 'LOINC:8716-3', '5', 'mm', 'Synthetic measure', 'exam', 'final', NULL, NULL),
  (9802, 9781, '2025-09-02 09:00:00', 9801, '98011', 'Default', 1, 1, '29545-1', '', '', 'Synthetic panel', 'exam', 'preliminary', NULL, NULL),
  (9803, 9781, '2025-09-02 09:00:00', 9801, '98011', 'Default', 1, 1, 'LOINC:32423-6', 'Looks normal', '', 'Synthetic part', 'exam', 'final', 9802, NULL),
  (9804, 9782, '2025-09-03 09:00:00', 9801, '98012', 'Default', 1, 1, 'LOINC:36643-5', 'SNOMED-CT:17621005', '', 'Synthetic film', 'imaging', '', NULL, 'Normal');
INSERT INTO forms (id, date, encounter, form_name, form_id, pid, groupname, authorized, deleted, formdir)
VALUES
  (9780, '2025-09-01 09:00:00', 98011, 'Observation Form', 9780, 9801, 'Default', 1, 0, 'observation'),
  (9781, '2025-09-02 09:00:00', 98011, 'Observation Form', 9781, 9801, 'Default', 1, 0, 'observation'),
  (9782, '2025-09-03 09:00:00', 98012, 'Observation Form', 9782, 9801, 'Default', 1, 0, 'observation');
DELETE FROM patient_treatment_intervention_preferences WHERE id BETWEEN 9801 AND 9809;
DELETE FROM patient_care_experience_preferences WHERE id BETWEEN 9801 AND 9809;
INSERT INTO patient_treatment_intervention_preferences (id, patient_id, observation_code, observation_code_text, value_type, value_code, value_code_system, value_display, value_text, value_boolean, effective_datetime, status, note)
VALUES
  (9801, 9801, '81329-5', '', 'coded', 'LA33-6', 'http://loinc.org', 'Yes CPR', NULL, NULL, '2025-10-01 09:00:00', 'final', 'Synthetic wish'),
  (9802, 9801, '81330-3', 'Synthetic intubation', 'boolean', NULL, NULL, NULL, NULL, 0, '2025-10-02 09:00:00', 'amended', NULL),
  (9803, 9801, '81331-1', NULL, 'text', NULL, NULL, NULL, 'Synthetic words', NULL, '2025-10-03 09:00:00', '', NULL),
  (9804, 9801, '81332-9', NULL, 'coded', NULL, NULL, 'Only words', NULL, NULL, '2025-10-04 09:00:00', 'final', NULL);
INSERT INTO patient_care_experience_preferences (id, patient_id, observation_code, observation_code_text, value_type, value_text, effective_datetime, status)
VALUES
  (9801, 9801, '81364-2', NULL, 'text', 'Synthetic belief', '2025-10-05 09:00:00', 'final'),
  (9802, 9801, '81343-6', NULL, 'coded', NULL, '2025-10-06 09:00:00', 'final');
DELETE FROM form_history_sdoh WHERE id BETWEEN 9801 AND 9809;
INSERT INTO form_history_sdoh (id, pid, encounter, created_at, updated_at, created_by, updated_by, pregnancy_status, pregnancy_intent, food_insecurity)
VALUES
  (9801, 9801, 98011, '2025-11-01 09:00:00', '2025-11-02 09:00:00', 9601, 9601, 'pregnant', 'no_desire', 'yes'),
  (9802, 9801, NULL, '2025-11-03 09:00:00', '2025-11-03 09:00:00', NULL, NULL, 'synthetic words', NULL, NULL);
DELETE FROM categories_to_documents WHERE document_id IN (9795, 9796, 9797);
DELETE FROM documents WHERE id IN (9795, 9796, 9797);
INSERT INTO documents (id, type, size, date, url, mimetype, owner, revision, foreign_id, docdate, hash, name, path_depth, deleted)
VALUES
  (9795, 'file_url', 20, '2025-08-13 09:00:00', 'file:///golden/documents/9801/gold-9801', 'text/plain', 1, '2025-08-13 09:00:00', 9804, '2025-08-13', 'synthetic-hash-9795', 'gold-signed-order.txt', 1, 0),
  (9796, 'file_url', 20, '2025-08-14 09:00:00', 'file:///golden/documents/9801/gold-9801', 'text/plain', 1, '2025-08-14 09:00:00', 9804, '2025-08-14', 'synthetic-hash-9796', 'declined living will.txt', 1, 0),
  (9797, 'file_url', 20, '2025-08-15 09:00:00', 'file:///golden/documents/9801/gold-9801', 'text/plain', 1, '2025-08-15 09:00:00', 9804, '2025-08-15', 'synthetic-hash-9797', 'gold-poa.txt', 1, 0);
INSERT INTO categories_to_documents (category_id, document_id)
VALUES (7, 9795), (6, 9796), (8, 9797);
