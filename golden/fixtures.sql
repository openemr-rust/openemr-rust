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
