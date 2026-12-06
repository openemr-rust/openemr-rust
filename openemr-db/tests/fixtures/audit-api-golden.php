<?php
// Golden vectors for AU5.6-AU5.8: run with PHP 8.6, as LogTablesSink and
// audit_log_tamper_report.php compute them.
$api = [
    'log_id' => '123',
    'user_id' => 9401,
    'client_id' => 'Q1xV-client',
    'patient_id' => 42,
    'ip_address' => '198.51.100.7',
    'method' => 'GET',
    'request' => '/fhir/Patient',
    'request_url' => 'https://example.test/apis/default/fhir/Patient?_id=1',
    'request_body' => '',
    'response' => '{"resourceType":"Bundle"}',
    'created_time' => '2026-12-06 01:50:00',
];
echo hash('sha3-512', implode('', array_values($api))), "\n";
$api2 = $api;
$api2['client_id'] = '';
$api2['patient_id'] = 0;
$api2['request_url'] = null;
$api2['request_body'] = null;
$api2['response'] = "caf\u{e9}";
echo hash('sha3-512', implode('', array_values($api2))), "\n";
// Legacy row (checksum under 50 characters), as the tamper report recomputes it.
$iter = ['date' => '2019-01-02 03:04:05', 'event' => 'login', 'user' => 'admin', 'groupname' => 'Default',
    'comments' => 'success', 'patient_id' => null, 'success' => '1', 'checksum' => 'abc', 'crt_user' => null];
echo sha1($iter['date'] . $iter['event'] . $iter['user'] . $iter['groupname'] . $iter['comments'] . $iter['patient_id'] . $iter['success'] . $iter['checksum'] . $iter['crt_user']), "\n";
