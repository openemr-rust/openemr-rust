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
