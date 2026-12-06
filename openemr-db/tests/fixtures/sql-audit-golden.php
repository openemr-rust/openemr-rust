<?php
// SPDX-License-Identifier: GPL-3.0-or-later
// OpenEMR 8.6.0's own EventAuditLogger::auditSQLEvent, run with stand-ins
// for its database, session, and clock, over the cases in a JSON file
// (argv[2]). Prints, per case, the log row it would write, or null.
// Usage: php sql-audit-golden.php <openemr source> <cases.json>

namespace OpenEMR\Core\Traits { trait SingletonTrait {} }
namespace Psr\Clock { interface ClockInterface { public function now(): \DateTimeImmutable; } }
namespace Symfony\Component\HttpFoundation\Session { interface SessionInterface { public function get(string $name, mixed $default = null): mixed; } }
namespace {
    $src = $argv[1];
    foreach (['Audit/Event.php', 'Audit/SinkInterface.php', 'AuditLoggerInterface.php', 'BreakglassCheckerInterface.php', 'EventCategory.php', 'AuditConfig.php', 'EventAuditLogger.php'] as $f) {
        require_once "$src/src/Common/Logging/$f";
    }
    use OpenEMR\Common\Logging\{AuditConfig, EventAuditLogger, EventCategory};
    $out = [];
    foreach (json_decode(file_get_contents($argv[2]), true) as $case) {
        $c = $case['config'];
        $config = new AuditConfig(
            enabled: $c['enabled'],
            forceBreakglass: $c['force_breakglass'],
            queryEvents: $c['query_events'],
            httpRequestEvents: false,
            enabledEventTypes: array_map(fn ($v) => EventCategory::from($v), $c['categories']),
        );
        $sink = new class implements \OpenEMR\Common\Logging\Audit\SinkInterface {
            public array $events = [];
            public function record(\OpenEMR\Common\Logging\Audit\Event $event): void { $this->events[] = $event; }
        };
        $session = new class (['authUser' => $case['user'], 'authProvider' => 'Default', 'pid' => $case['session_pid']]) implements \Symfony\Component\HttpFoundation\Session\SessionInterface {
            public function __construct(private array $values) {}
            public function get(string $name, mixed $default = null): mixed { return $this->values[$name] ?? $default; }
        };
        $breakglass = new class ($c['breakglass_users']) implements \OpenEMR\Common\Logging\BreakglassCheckerInterface {
            public function __construct(private array $users) {}
            public function isBreakglassUser(string $username): bool { return in_array($username, $this->users, true); }
        };
        $clock = new class implements \Psr\Clock\ClockInterface {
            public function now(): \DateTimeImmutable { return new \DateTimeImmutable('2026-12-06 01:02:03'); }
        };
        $logger = new EventAuditLogger(
            sink: $sink,
            session: $session,
            config: $config,
            breakglassChecker: $breakglass,
            clock: $clock,
        );
        $logger->auditSQLEvent($case['statement'], $case['outcome'], $case['binds']);
        $e = $sink->events[0] ?? null;
        $out[] = $e === null ? null : [
            'event' => $e->event,
            'category' => $e->category,
            'comments' => base64_decode($e->comments),
            'patient_id' => $e->patientId,
            'success' => $e->success,
        ];
    }
    echo json_encode($out, JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES | JSON_PRETTY_PRINT), "\n";
}
