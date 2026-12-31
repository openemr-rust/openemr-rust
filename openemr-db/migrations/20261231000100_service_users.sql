-- SC2.25: the installer's service users, for an installation whose first user
-- was made before AC4.192. Written by hand, after OpenEMR's own upgrade
-- (sql/6_0_0-to-6_1_0_upgrade.sql, "#IfNotRow users username oe-system").
-- With no user yet it does nothing: the first user brings them, or an import.
DO $$
DECLARE
  aro integer;
BEGIN
  IF NOT EXISTS (SELECT 1 FROM users) THEN
    RETURN;
  END IF;
  INSERT INTO users (username, password, lname, authorized, active)
    SELECT v.username, 'NoLogin', v.lname, 0, 0
      FROM (VALUES (1, 'phimail-service', 'phiMail Gateway'),
                   (2, 'portal-user', 'Patient Portal User'),
                   (3, 'oe-system', 'System Operation User')) AS v (n, username, lname)
     WHERE NOT EXISTS (SELECT 1 FROM users u WHERE u.username = v.username COLLATE openemr_ci)
     ORDER BY v.n;
  -- An ARO there already keeps the groups the site gave it.
  IF EXISTS (SELECT 1 FROM gacl_aro
              WHERE section_value = 'users' AND value = 'oe-system' COLLATE openemr_ci) THEN
    RETURN;
  END IF;
  SELECT greatest((SELECT max(id) FROM gacl_aro), (SELECT max(id) FROM gacl_aro_seq), 9) + 1 INTO aro;
  INSERT INTO gacl_aro (id, section_value, value, order_value, name, hidden)
    VALUES (aro, 'users', 'oe-system', 10, 'System Operation User', 0);
  INSERT INTO gacl_groups_aro_map (group_id, aro_id)
    SELECT id, aro FROM gacl_aro_groups WHERE value = 'admin';
  UPDATE gacl_aro_seq SET id = aro;
  IF NOT FOUND THEN
    INSERT INTO gacl_aro_seq (id) VALUES (aro);
  END IF;
END
$$;
