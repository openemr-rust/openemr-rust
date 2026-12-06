-- The version row as OpenEMR's installer sets it (Installer::add_version_info,
-- SC2.22): database.sql inserts zeros, and the installer copies version.php.
-- Values from version.php at the vendored commit (OpenEMR 8.6.0, schema 589,
-- 72d558ee), whose tag is '-dev'.
UPDATE "version" SET "v_major" = 8, "v_minor" = 6, "v_patch" = 0, "v_realpatch" = 0,
    "v_tag" = '-dev', "v_database" = 589, "v_acl" = 15;
