"""Release decisions shared by container scans and policy tests (CP14.19)."""
from datetime import date
from pathlib import Path


def exceptions(path):
    accepted = set()
    for line in Path(path).read_text().splitlines():
        if not line.strip() or line.startswith("#"):
            continue
        finding, package, owner, expiry, mitigation, reason = line.split("\t")
        if not all(s.strip() for s in (finding, package, owner, mitigation, reason)):
            raise ValueError("incomplete vulnerability exception")
        if date.fromisoformat(expiry) > date.today():
            accepted.add((finding, package))
    return accepted


def blocked(finding):
    kev = str(finding.get("Status", "")).lower() == "kev" or bool(finding.get("CISAKEV"))
    return kev or (finding.get("Severity") in ("HIGH", "CRITICAL") and bool(finding.get("FixedVersion")))


def affected(advisory, references, packages, accepted):
    return [package for package in packages
            if (advisory, package) not in accepted
            and (not references or any((cve, package) not in accepted for cve in references))]
