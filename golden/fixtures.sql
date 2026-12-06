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
DELETE FROM facility WHERE id > 3;
INSERT INTO facility (id, name, phone, fax, street, city, state, postal_code, country_code, federal_ein, email, facility_npi, color)
VALUES (9701, 'Golden Fixture Clinic', '555-0100', '555-0101', '1 Main St', 'Lakeside', 'CA', '90210', 'US', '12-3456789', 'clinic@example.org', '1234567893', '#FFCC00');
DELETE FROM users WHERE lname = 'Postgold';
DELETE FROM patient_history WHERE pid BETWEEN 9801 AND 9809;
DELETE FROM contact_address WHERE contact_id BETWEEN 9801 AND 9809;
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
  (9814, '2025-02-04 10:00:00', 'dental', 'Cavity', NULL, NULL, '', 1, NULL, 9803, '2025-02-04 10:05:00');
INSERT INTO issue_encounter (id, pid, list_id, encounter, resolved) VALUES (9801, 9801, 9801, 98011, 0), (9802, 9801, 9801, 98012, 1);
DELETE FROM openemr_postcalendar_events WHERE pc_eid BETWEEN 9801 AND 9899;
INSERT INTO openemr_postcalendar_events (pc_eid, pc_catid, pc_multiple, pc_aid, pc_pid, pc_title, pc_time, pc_hometext, pc_informant, pc_eventDate, pc_duration, pc_startTime, pc_endTime, pc_website, pc_eventstatus, pc_sharing, pc_apptstatus, pc_facility, pc_billing_location, pc_room)
VALUES
  (9801, 5, 0, '9601', '9801', 'Office Visit', '2025-03-01 08:00:00', 'Checkup', '1', '2025-03-10', 900, '09:00:00', '09:15:00', NULL, 1, 1, '-', 3, 3, 'Room 1'),
  (9802, 10, 0, '', '09801', 'Follow Up', '2025-03-02 08:00:00', '', '1', '2025-03-11', 1800, '10:30:00', '11:00:00', 'https://example.org', 1, 1, '@', 0, 0, ''),
  (9803, 5, 0, '9604', '9803', 'Carol', NULL, NULL, NULL, '2025-03-12', 0, NULL, NULL, NULL, 0, 0, '-', 9701, 3, ''),
  (9804, 5, 0, NULL, '9809', 'Nobody', NULL, NULL, NULL, '2025-03-13', 0, NULL, NULL, NULL, 0, 0, '-', 3, 3, '');
