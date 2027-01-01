# Parity matrix

How far each area is, by the ladder of `W0.12` in [`index.md`](index.md). As of
2026-12-31, against OpenEMR 8.6.0 (`W0.9`). It claims nothing beyond the
evidence each specification names (`W0.13`).

An area has the highest level that **every** one of its requirements reaches:

- **Parity-tested**: each is covered by golden cases, whose answers were
  recorded from OpenEMR and are compared in CI. The differences that are
  intended are listed with their reasons in
  `openemr-server/tests/golden/`, `differences.json`.
- **Implemented**: each is named by a test, or by a line of evidence.
- **Specified**: at least one is not. Most such areas are built all the same;
  "Tested" says how many of their requirements have evidence.
- **Certified-tested**: none. No external tool (Inferno, Cypress, a C-CDA
  validator) has been run.

| Level | Areas |
| --- | --- |
| Certified-tested | 0 |
| Parity-tested | 91 |
| Implemented | 85 |
| Specified | 1 |

A golden case covers what it asks and no more. "Golden" is counted for the two
APIs only: other areas are also checked against values made by OpenEMR or PHP
(password hashes, encrypted values, 26 OAuth 2 answers), as their
specifications say, but not requirement by requirement.

## Sign-in and access

From [`access/index.md`](access/index.md).

| Area | Requirements | Tested | Golden | Level |
| --- | --- | --- | --- | --- |
| Model | `AC4.1` | 1 of 1 | 0 of 1 | Implemented |
| Decision | `AC4.2`–`AC4.7` | 6 of 6 | 0 of 6 | Implemented |
| Defaults | `AC4.8`–`AC4.12`, `AC4.192` | 6 of 6 | 0 of 6 | Implemented |
| Passwords | `AC4.20`–`AC4.24` | 5 of 5 | 0 of 5 | Implemented |
| Login | `AC4.30`–`AC4.36` | 7 of 7 | 0 of 7 | Implemented |
| Login in the database | `AC4.37`–`AC4.40`, `AC4.189` | 5 of 5 | 0 of 5 | Implemented |
| Signing in | `AC4.41`–`AC4.46`, `AC4.191`, `AC4.193` | 8 of 8 | 0 of 8 | Implemented |
| Checking access on routes | `AC4.47`–`AC4.48` | 2 of 2 | 0 of 2 | Implemented |
| The sign-in page | `AC4.49` | 1 of 1 | 0 of 1 | Implemented |
| Block notices | `AC4.50` | 1 of 1 | 0 of 1 | Implemented |
| Changing one's own password | `AC4.51`–`AC4.54` | 4 of 4 | 0 of 4 | Implemented |
| The change-password page | `AC4.55` | 1 of 1 | 0 of 1 | Implemented |
| Encrypted values | `AC4.56`–`AC4.57`, `AC4.61` | 3 of 3 | 0 of 3 | Implemented |
| TOTP second factor | `AC4.58`–`AC4.60`, `AC4.62`–`AC4.73` | 15 of 15 | 0 of 15 | Implemented |

## OAuth 2 and SMART

From [`access/oauth2.md`](access/oauth2.md).

| Area | Requirements | Tested | Golden | Level |
| --- | --- | --- | --- | --- |
| Endpoints | `AC4.74`–`AC4.75`, `AC4.181`–`AC4.182` | 4 of 4 | 0 of 4 | Implemented |
| Grants and lifetimes | `AC4.76`–`AC4.78` | 3 of 3 | 0 of 3 | Implemented |
| Discovery | `AC4.79`–`AC4.80` | 2 of 2 | 0 of 2 | Implemented |
| Client registration | `AC4.81`–`AC4.91`, `AC4.188` | 12 of 12 | 0 of 12 | Implemented |
| The authorization request | `AC4.92`–`AC4.99`, `AC4.187` | 9 of 9 | 0 of 9 | Implemented |
| Login | `AC4.100`–`AC4.106`, `AC4.183`–`AC4.184`, `AC4.190` | 10 of 10 | 0 of 10 | Implemented |
| Consent and the code | `AC4.107`–`AC4.113`, `AC4.185` | 8 of 8 | 0 of 8 | Implemented |
| The token endpoint and client authentication | `AC4.114`–`AC4.121` | 8 of 8 | 0 of 8 | Implemented |
| The password and refresh grants | `AC4.122`–`AC4.128` | 7 of 7 | 0 of 7 | Implemented |
| The tokens | `AC4.129`–`AC4.135` | 7 of 7 | 0 of 7 | Implemented |
| Introspection | `AC4.136`–`AC4.141` | 6 of 6 | 0 of 6 | Implemented |
| Logout | `AC4.142`–`AC4.145` | 4 of 4 | 0 of 4 | Implemented |
| The server's keys | `AC4.146`–`AC4.149` | 4 of 4 | 0 of 4 | Implemented |
| The scope grammar | `AC4.150`–`AC4.156` | 7 of 7 | 0 of 7 | Implemented |
| The server's scopes | `AC4.157`–`AC4.162` | 6 of 6 | 0 of 6 | Implemented |
| The consent cards | `AC4.163`–`AC4.167` | 5 of 5 | 0 of 5 | Implemented |
| The SMART paths | `AC4.168`–`AC4.174`, `AC4.186` | 7 of 8 | 0 of 8 | Specified |
| Reading a registration | `AC4.175`–`AC4.179` | 5 of 5 | 0 of 5 | Implemented |
| Error bodies | `AC4.180` | 1 of 1 | 0 of 1 | Implemented |

## Standard API

From [`api/index.md`](api/index.md).

| Area | Requirements | Tested | Golden | Level |
| --- | --- | --- | --- | --- |
| Surface | `AP6.1`–`AP6.8`, `AP6.132`–`AP6.138`, `AP6.143`–`AP6.144` | 17 of 17 | 4 of 17 | Implemented |
| Bearer tokens | `AP6.10`–`AP6.21` | 12 of 12 | 0 of 12 | Implemented |
| Resource scopes and ACL | `AP6.24`–`AP6.27` | 4 of 4 | 0 of 4 | Implemented |
| Version and product | `AP6.22`–`AP6.23` | 2 of 2 | 0 of 2 | Implemented |
| Lists | `AP6.28` | 1 of 1 | 1 of 1 | Parity-tested |
| Service answers | `AP6.29`–`AP6.30`, `AP6.33` | 3 of 3 | 3 of 3 | Parity-tested |
| Facilities | `AP6.31`–`AP6.32` | 2 of 2 | 2 of 2 | Parity-tested |
| Practitioners | `AP6.34`–`AP6.35` | 2 of 2 | 2 of 2 | Parity-tested |
| Users | `AP6.36`–`AP6.37` | 2 of 2 | 2 of 2 | Parity-tested |
| Facility writes | `AP6.38`–`AP6.40` | 3 of 3 | 3 of 3 | Parity-tested |
| Practitioner writes | `AP6.41`–`AP6.43` | 3 of 3 | 3 of 3 | Parity-tested |
| Patients | `AP6.44`–`AP6.46` | 3 of 3 | 3 of 3 | Parity-tested |
| Patient writes | `AP6.47`–`AP6.49` | 3 of 3 | 3 of 3 | Parity-tested |
| Encounters | `AP6.50`–`AP6.52` | 3 of 3 | 3 of 3 | Parity-tested |
| Encounter writes | `AP6.53`–`AP6.55` | 3 of 3 | 3 of 3 | Parity-tested |
| SOAP notes | `AP6.56`–`AP6.58` | 3 of 3 | 3 of 3 | Parity-tested |
| Vitals | `AP6.59`–`AP6.72` | 14 of 14 | 14 of 14 | Parity-tested |
| Appointments | `AP6.73`–`AP6.76` | 4 of 4 | 4 of 4 | Parity-tested |
| Immunizations | `AP6.77`–`AP6.78` | 2 of 2 | 2 of 2 | Parity-tested |
| Drugs | `AP6.79`–`AP6.80` | 2 of 2 | 2 of 2 | Parity-tested |
| Prescriptions | `AP6.81`–`AP6.84` | 4 of 4 | 4 of 4 | Parity-tested |
| Procedures | `AP6.85`–`AP6.86` | 2 of 2 | 2 of 2 | Parity-tested |
| Insurance companies | `AP6.87`–`AP6.91` | 5 of 5 | 5 of 5 | Parity-tested |
| Documents | `AP6.92`–`AP6.97` | 6 of 6 | 6 of 6 | Parity-tested |
| Employers | `AP6.98`–`AP6.101` | 4 of 4 | 4 of 4 | Parity-tested |
| Insurance policies | `AP6.102`–`AP6.108` | 7 of 7 | 7 of 7 | Parity-tested |
| Reopening charges | `AP6.109`–`AP6.112` | 4 of 4 | 4 of 4 | Parity-tested |
| Patient messages | `AP6.113`–`AP6.114` | 2 of 2 | 2 of 2 | Parity-tested |
| Patient transactions | `AP6.115`–`AP6.118` | 4 of 4 | 4 of 4 | Parity-tested |
| A saved referral's task | `AP6.139`–`AP6.142` | 4 of 4 | 0 of 4 | Implemented |
| Background services | `AP6.119`–`AP6.123` | 5 of 5 | 5 of 5 | Parity-tested |
| Session callers | `AP6.124`–`AP6.129` | 6 of 6 | 0 of 6 | Implemented |
| Additions for the user interface | `AP6.130`–`AP6.131` | 2 of 2 | 0 of 2 | Implemented |
| Routes | `AP6.9` | 1 of 1 | 0 of 1 | Implemented |

## FHIR API

From [`fhir/index.md`](fhir/index.md).

| Area | Requirements | Tested | Golden | Level |
| --- | --- | --- | --- | --- |
| Routes and access | `FH7.1`–`FH7.5` | 5 of 5 | 1 of 5 | Implemented |
| Requests | `FH7.6`–`FH7.11` | 6 of 6 | 4 of 6 | Implemented |
| A request in a patient's context | `FH7.26`–`FH7.29` | 4 of 4 | 0 of 4 | Implemented |
| What the server says it can do | `FH7.23`–`FH7.25` | 3 of 3 | 0 of 3 | Implemented |
| Patient | `FH7.12`–`FH7.16` | 5 of 5 | 5 of 5 | Parity-tested |
| Patient search | `FH7.17`–`FH7.22`, `FH7.312`, `FH7.319`–`FH7.321` | 10 of 10 | 10 of 10 | Parity-tested |
| Patient writes | `FH7.200`–`FH7.207` | 8 of 8 | 8 of 8 | Parity-tested |
| Whose patient a write may touch | `FH7.346`–`FH7.347`, `FH7.351` | 3 of 3 | 0 of 3 | Implemented |
| Practitioner writes | `FH7.208`–`FH7.212` | 5 of 5 | 5 of 5 | Parity-tested |
| Organization writes | `FH7.213`–`FH7.217` | 5 of 5 | 5 of 5 | Parity-tested |
| Condition writes | `FH7.218`–`FH7.224` | 7 of 7 | 7 of 7 | Parity-tested |
| AllergyIntolerance writes | `FH7.225`–`FH7.228` | 4 of 4 | 4 of 4 | Parity-tested |
| Immunization writes | `FH7.229`–`FH7.234` | 6 of 6 | 6 of 6 | Parity-tested |
| Goal writes | `FH7.235`–`FH7.239` | 5 of 5 | 5 of 5 | Parity-tested |
| CarePlan writes | `FH7.240`–`FH7.244` | 5 of 5 | 5 of 5 | Parity-tested |
| CareTeam writes | `FH7.245`–`FH7.249` | 5 of 5 | 5 of 5 | Parity-tested |
| PractitionerRole writes | `FH7.250`–`FH7.253` | 4 of 4 | 4 of 4 | Parity-tested |
| Person writes | `FH7.254`–`FH7.257` | 4 of 4 | 4 of 4 | Parity-tested |
| Medication writes | `FH7.258`–`FH7.261` | 4 of 4 | 4 of 4 | Parity-tested |
| Device writes | `FH7.262`–`FH7.265` | 4 of 4 | 4 of 4 | Parity-tested |
| RelatedPerson writes | `FH7.266`–`FH7.270` | 5 of 5 | 5 of 5 | Parity-tested |
| Appointment writes | `FH7.271`–`FH7.274` | 4 of 4 | 4 of 4 | Parity-tested |
| Coverage writes | `FH7.275`–`FH7.279` | 5 of 5 | 5 of 5 | Parity-tested |
| ServiceRequest writes | `FH7.280`–`FH7.285` | 6 of 6 | 6 of 6 | Parity-tested |
| Writes OpenEMR declines | `FH7.286` | 1 of 1 | 1 of 1 | Parity-tested |
| Encounter writes | `FH7.287`–`FH7.290` | 4 of 4 | 4 of 4 | Parity-tested |
| Observation writes | `FH7.291`–`FH7.296` | 6 of 6 | 6 of 6 | Parity-tested |
| MedicationRequest writes | `FH7.297`–`FH7.300` | 4 of 4 | 4 of 4 | Parity-tested |
| Task writes | `FH7.301`–`FH7.306` | 6 of 6 | 6 of 6 | Parity-tested |
| A referral's task | `FH7.342`–`FH7.343` | 2 of 2 | 0 of 2 | Implemented |
| A client limited to an address book entry | `FH7.344`–`FH7.345` | 2 of 2 | 0 of 2 | Implemented |
| Encounter | `FH7.30`–`FH7.35` | 6 of 6 | 6 of 6 | Parity-tested |
| Condition | `FH7.36`–`FH7.43`, `FH7.349` | 9 of 9 | 9 of 9 | Parity-tested |
| AllergyIntolerance | `FH7.44`–`FH7.49` | 6 of 6 | 6 of 6 | Parity-tested |
| Immunization | `FH7.50`–`FH7.54` | 5 of 5 | 5 of 5 | Parity-tested |
| MedicationRequest | `FH7.55`–`FH7.58` | 4 of 4 | 4 of 4 | Parity-tested |
| Observation: vital signs | `FH7.59`–`FH7.64`, `FH7.329` | 7 of 7 | 7 of 7 | Parity-tested |
| Observation: average blood pressures | `FH7.155`–`FH7.157` | 3 of 3 | 0 of 3 | Implemented |
| Observation: laboratory results | `FH7.65`–`FH7.68` | 4 of 4 | 4 of 4 | Parity-tested |
| Observation: observation form entries | `FH7.142`–`FH7.144` | 3 of 3 | 3 of 3 | Parity-tested |
| Observation: stated preferences | `FH7.145`–`FH7.147` | 3 of 3 | 3 of 3 | Parity-tested |
| Observation: occupation and sexual orientation | `FH7.148`–`FH7.150` | 3 of 3 | 0 of 3 | Implemented |
| Observation: pregnancy and screening history | `FH7.151`–`FH7.152` | 2 of 2 | 2 of 2 | Parity-tested |
| Observation: advance directives on file | `FH7.153`–`FH7.154` | 2 of 2 | 2 of 2 | Parity-tested |
| Observation: smoking | `FH7.69`–`FH7.72` | 4 of 4 | 4 of 4 | Parity-tested |
| Practitioner | `FH7.73`–`FH7.77`, `FH7.322` | 6 of 6 | 6 of 6 | Parity-tested |
| Organization | `FH7.78`–`FH7.81`, `FH7.323` | 5 of 5 | 5 of 5 | Parity-tested |
| Location | `FH7.82`–`FH7.86`, `FH7.324` | 6 of 6 | 6 of 6 | Parity-tested |
| Procedure | `FH7.87`–`FH7.92` | 6 of 6 | 6 of 6 | Parity-tested |
| DiagnosticReport: laboratory | `FH7.93`–`FH7.96`, `FH7.327` | 5 of 5 | 5 of 5 | Parity-tested |
| DiagnosticReport: clinical notes | `FH7.128`–`FH7.131` | 4 of 4 | 4 of 4 | Parity-tested |
| DocumentReference: clinical notes | `FH7.132`–`FH7.135`, `FH7.328` | 5 of 5 | 5 of 5 | Parity-tested |
| DocumentReference and Binary: filed documents | `FH7.136`–`FH7.141` | 6 of 6 | 6 of 6 | Parity-tested |
| Coverage | `FH7.158`–`FH7.161`, `FH7.331` | 5 of 5 | 5 of 5 | Parity-tested |
| Appointment | `FH7.162`–`FH7.165` | 4 of 4 | 4 of 4 | Parity-tested |
| Provenance | `FH7.166`–`FH7.168`, `FH7.307`–`FH7.311`, `FH7.313`–`FH7.318`, `FH7.348` | 15 of 15 | 15 of 15 | Parity-tested |
| Medication | `FH7.169`–`FH7.171` | 3 of 3 | 3 of 3 | Parity-tested |
| MedicationDispense | `FH7.172`–`FH7.174` | 3 of 3 | 3 of 3 | Parity-tested |
| PractitionerRole | `FH7.175`–`FH7.177` | 3 of 3 | 3 of 3 | Parity-tested |
| Person | `FH7.178`–`FH7.180` | 3 of 3 | 3 of 3 | Parity-tested |
| Group | `FH7.181`–`FH7.183` | 3 of 3 | 3 of 3 | Parity-tested |
| Task | `FH7.184`–`FH7.186`, `FH7.325` | 4 of 4 | 4 of 4 | Parity-tested |
| Media | `FH7.187`–`FH7.189` | 3 of 3 | 3 of 3 | Parity-tested |
| Questionnaire | `FH7.190`–`FH7.192` | 3 of 3 | 3 of 3 | Parity-tested |
| QuestionnaireResponse | `FH7.193`–`FH7.195` | 3 of 3 | 3 of 3 | Parity-tested |
| ValueSet | `FH7.196`–`FH7.198` | 3 of 3 | 3 of 3 | Parity-tested |
| OperationDefinition | `FH7.199` | 1 of 1 | 1 of 1 | Parity-tested |
| Bulk data export | `FH7.332`–`FH7.341` | 10 of 10 | 0 of 10 | Implemented |
| Goal | `FH7.97`–`FH7.100`, `FH7.326`, `FH7.352` | 6 of 6 | 6 of 6 | Parity-tested |
| CarePlan | `FH7.101`–`FH7.104` | 4 of 4 | 4 of 4 | Parity-tested |
| CareTeam | `FH7.105`–`FH7.108` | 4 of 4 | 4 of 4 | Parity-tested |
| RelatedPerson | `FH7.109`–`FH7.113` | 5 of 5 | 5 of 5 | Parity-tested |
| Device | `FH7.114`–`FH7.117` | 4 of 4 | 4 of 4 | Parity-tested |
| Specimen | `FH7.118`–`FH7.121`, `FH7.330` | 5 of 5 | 5 of 5 | Parity-tested |
| ServiceRequest | `FH7.122`–`FH7.127`, `FH7.350` | 7 of 7 | 7 of 7 | Parity-tested |

## User interface

From [`ui/index.md`](ui/index.md).

| Area | Requirements | Tested | Golden | Level |
| --- | --- | --- | --- | --- |
| Rules | `UI8.1`–`UI8.47` | 47 of 47 | 0 of 47 | Implemented |

`UI8.4` is not built in full: a translated page still says `lang="en"`, which
waits for a decision (`W-15`).

## Audit log

From [`audit-log/index.md`](audit-log/index.md).

| Area | Requirements | Tested | Golden | Level |
| --- | --- | --- | --- | --- |
| Events | `AU5.1`–`AU5.5` | 5 of 5 | 0 of 5 | Implemented |
| API requests | `AU5.6`–`AU5.7`, `AU5.16`–`AU5.23` | 10 of 10 | 0 of 10 | Implemented |
| Tamper report | `AU5.8`–`AU5.9` | 2 of 2 | 0 of 2 | Implemented |
| SQL statements | `AU5.10`–`AU5.12` | 3 of 3 | 0 of 3 | Implemented |
| Requests | `AU5.13` | 1 of 1 | 0 of 1 | Implemented |
| Tamper report service | `AU5.14` | 1 of 1 | 0 of 1 | Implemented |
| Tamper report page | `AU5.15` | 1 of 1 | 0 of 1 | Implemented |

## Translation

From [`translation/index.md`](translation/index.md).

| Area | Requirements | Tested | Golden | Level |
| --- | --- | --- | --- | --- |
| Lookup | `TR13.1`–`TR13.5` | 5 of 5 | 0 of 5 | Implemented |
| Serving | `TR13.6`–`TR13.7` | 2 of 2 | 0 of 2 | Implemented |
| The sign-in language | `TR13.8`–`TR13.10` | 3 of 3 | 0 of 3 | Implemented |
| Pages | `TR13.11`–`TR13.12` | 2 of 2 | 0 of 2 | Implemented |

## Import from MySQL

From [`migration/index.md`](migration/index.md).

| Area | Requirements | Tested | Golden | Level |
| --- | --- | --- | --- | --- |
| The run | `MG3.1`–`MG3.6`, `MG3.18` | 7 of 7 | 0 of 7 | Implemented |
| Values | `MG3.7`–`MG3.13` | 7 of 7 | 0 of 7 | Implemented |
| Files | `MG3.14` | 1 of 1 | 0 of 1 | Implemented |
| Report and verifier | `MG3.15`–`MG3.16` | 2 of 2 | 0 of 2 | Implemented |
| The command | `MG3.17` | 1 of 1 | 0 of 1 | Implemented |

## Schema

From [`schema/index.md`](schema/index.md).

| Area | Requirements | Tested | Golden | Level |
| --- | --- | --- | --- | --- |
| Generation | `SC2.1`–`SC2.3` | 3 of 3 | 0 of 3 | Implemented |
| Names | `SC2.4`–`SC2.5` | 2 of 2 | 0 of 2 | Implemented |
| Types | `SC2.6`–`SC2.7`, `SC2.17` | 3 of 3 | 0 of 3 | Implemented |
| Nullability, defaults, identity | `SC2.8`–`SC2.12` | 5 of 5 | 0 of 5 | Implemented |
| Keys and comments | `SC2.13`–`SC2.16` | 4 of 4 | 0 of 4 | Implemented |
| Seed rows | `SC2.18`–`SC2.25` | 8 of 8 | 0 of 8 | Implemented |

## Operations

From [`operations/index.md`](operations/index.md).

| Area | Requirements | Tested | Golden | Level |
| --- | --- | --- | --- | --- |
| Database server | `OS1.1`, `OS1.6` | 2 of 2 | 0 of 2 | Implemented |
| Configuration | `OS1.3` | 1 of 1 | 0 of 1 | Implemented |
| Transport | `OS1.4`, `OS1.7`, `OS1.10` | 3 of 3 | 0 of 3 | Implemented |
| Health | `OS1.2`, `OS1.12` | 2 of 2 | 0 of 2 | Implemented |
| Migrations | `OS1.5` | 1 of 1 | 0 of 1 | Implemented |
| User interface | `OS1.8`, `OS1.11` | 2 of 2 | 0 of 2 | Implemented |
| Package distribution | `OS1.13`–`OS1.15` | 3 of 3 | 0 of 3 | Implemented |

## Containerization with Podman

From [`containerization-with-podman/index.md`](containerization-with-podman/index.md).

| Area | Requirements | Tested | Golden | Level |
| --- | --- | --- | --- | --- |
| Keep the supply chain independent | `CP14.1`–`CP14.6` | 6 of 6 | 0 of 6 | Implemented |
| Choose the smallest practical runtime | `CP14.7`–`CP14.11` | 5 of 5 | 0 of 5 | Implemented |
| Limit privileges | `CP14.12`–`CP14.16` | 5 of 5 | 0 of 5 | Implemented |
| Verify and publish | `CP14.17`–`CP14.22` | 6 of 6 | 0 of 6 | Implemented |
| Test independence | `CP14.23`–`CP14.26` | 4 of 4 | 0 of 4 | Implemented |

## Not specified

These parts of OpenEMR have no requirements here yet, so no level.

| Area | Planned as |
| --- | --- |
| Billing: fee sheet, claims, X12, remittance, eligibility, statements | `BL9` |
| C-CDA, QRDA, HL7 v2 laboratory orders and results, Direct messages | `IO10` |
| Decision rules, quality measures, automated measure calculation | `CQ11` |
| Patient portal | `PT12` |
| Electronic prescribing, telehealth, fax and SMS, other modules | none yet |
| Reports, except the audit report | none yet |
| Layout-based forms, and the encounter forms besides SOAP notes and vitals | none yet |
| Administration screens | none yet |

The screens not built are listed in [`ui/index.md`](ui/index.md), "Inventory".
