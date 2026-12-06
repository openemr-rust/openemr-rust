<?php
// SPDX-License-Identifier: GPL-3.0-or-later
// xlCleanup's two pattern lists, copied from OpenEMR 8.6.0
// library/translation.inc.php, run by PHP's preg_replace over a JSON list
// of strings on stdin. Prints [safe, no_safe_apostrophe] pairs; the table in
// tests/translation.rs was made with it (PHP 8.6.0, 2026-12-06).
$in = json_decode(file_get_contents('php://stdin'), true);
$out = [];
foreach ($in as $s) {
  $a = preg_replace(['/\n/','/\r/','/"/',"/'/",'/\{\{.*\}\}/'], [' ','','`','`',''], $s);
  $b = preg_replace(['/\n/','/\r/','/\{\{.*\}\}/'], [' ','',''], $s);
  $out[] = [$a, $b];
}
echo json_encode($out, JSON_UNESCAPED_UNICODE);
