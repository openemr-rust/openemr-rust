# openemr

**OpenEMR, rewritten in Rust.** This is research work in progress.

> **Do not use this with real patient data.** It is not certified, not
> audited, and not in production use. Passing a test tool is not ONC
> certification.

> **Independent project.** It is not affiliated with, endorsed by, or
> supported by the OpenEMR project or the OpenEMR Foundation. "OpenEMR"
> names the software being reimplemented.

**This crate has no code you can call.** It holds the `openemr` name and
describes the project. The work is in the repository:
<https://github.com/openemr-rust/openemr-rust>.

## What OpenEMR is

[OpenEMR](https://github.com/openemr/openemr) is an open-source electronic
health record and medical practice management system. Clinics use it to
keep patient records, schedule appointments, document visits, write
prescriptions, bill insurers, and give patients a portal, and other systems
connect to it through its REST and FHIR APIs.

It is a large, long-lived PHP application on MySQL or MariaDB. The release
this project targets, 8.6.0, has 297 database tables, 100 standard REST
routes, 136 FHIR R4 routes, and about 35 kinds of encounter form.

## Why port it to Rust

The aim is to keep what OpenEMR does, and the data clinics already have,
on a foundation that catches more mistakes before software runs.

- **Mistakes found at build time.** Rust's type system rules out many
  errors that a PHP application meets only when a request reaches the code,
  such as using a missing value as if it were there. This project forbids
  `unsafe` code.
- **Database queries checked early.** Many queries are verified against the
  PostgreSQL schema when the code compiles, using
  [sqlx](https://crates.io/crates/sqlx).
- **One server program.** The back end builds to a native binary, and the
  web interface builds to static files.
- **Rules in one place.** Access and clinical rules sit below the HTTP
  layer, so the API, the web interface, imports, and background work obey
  the same ones.
- **A stricter database.** PostgreSQL 19 replaces MySQL, with an importer
  that checks the copy against the original.
- **Written requirements.** Behaviour is specified before it is built, and
  compared with answers recorded from PHP OpenEMR.

Rust does not by itself make medical software safe or correct. A rewrite
can also introduce faults that the original does not have, which is why
this project compares the two and records where they differ. No performance
claim is made: it has not been measured.

## What stays and what changes

| | OpenEMR | This project |
| --- | --- | --- |
| Language | PHP | Rust |
| Database | MySQL or MariaDB | PostgreSQL 19, keeping OpenEMR's table and column names where the meaning is unchanged |
| Web interface | Server-rendered pages with jQuery and Angular 1 | SvelteKit and Svelte, with the Lily Design System |
| APIs | Standard REST, FHIR R4, OAuth 2, SMART | The same paths and answers, as the compatibility goal |
| Licence | GPL-3.0-or-later | GPL-3.0-or-later |

Where this project deliberately answers differently from OpenEMR, the
specification says so and gives the reason.

## Subprojects

One repository holds a Cargo workspace and one web package.

| Subproject | What it does |
| --- | --- |
| [`openemr-core`](https://github.com/openemr-rust/openemr-rust/tree/main/openemr-core) | Domain types and rules, with no input or output and no dependencies |
| [`openemr-db`](https://github.com/openemr-rust/openemr-rust/tree/main/openemr-db) | PostgreSQL access: schema migrations, queries, and audit logging |
| [`openemr-auth`](https://github.com/openemr-rust/openemr-rust/tree/main/openemr-auth) | Password hashes, multi-factor codes, security keys, and signing keys compatible with OpenEMR's |
| [`openemr-server`](https://github.com/openemr-rust/openemr-rust/tree/main/openemr-server) | The HTTP service, on [Axum](https://crates.io/crates/axum) and [Axa](https://crates.io/crates/axa): sign-in, OAuth 2, and the standard REST API |
| [`openemr-schema`](https://github.com/openemr-rust/openemr-rust/tree/main/openemr-schema) | Generates the PostgreSQL schema from OpenEMR's MySQL schema |
| [`openemr-migrate`](https://github.com/openemr-rust/openemr-rust/tree/main/openemr-migrate) | Copies an OpenEMR 8.6.0 database into PostgreSQL and verifies the copy |
| [`openemr-web`](https://github.com/openemr-rust/openemr-rust/tree/main/openemr-web) | The web interface (a pnpm package, not a Rust crate) |
| `openemr` | This crate: the project's name and description |

Every crate is published to crates.io, all at the same version; `openemr`
holds only the description. The libraries serve the application: their
interfaces change with it, so depend on them only at an exact version.

## Where things stand

As of 15 December 2026, on `main`.

| Area | State |
| --- | --- |
| Sign-in, multi-factor authentication, access control | Working |
| OAuth 2 server with SMART support | Working: client registration, PKCE, client assertions, tokens, and the standalone launch. The EHR launch is not done |
| Standard REST API | All 100 routes answer, with the gaps below |
| FHIR R4 API | Every resource OpenEMR serves answers read and search, and `Patient`, `Practitioner`, (facility) `Organization`, `Condition`, `Immunization`, `Goal`, `CarePlan`, `CareTeam`, `PractitionerRole`, `Person`, `Medication`, `Device`, `RelatedPerson`, `Coverage`, `ServiceRequest`, `Encounter`, vital-sign `Observation`, `MedicationRequest` and `Task` create and update, and `AllergyIntolerance` and `Appointment` create. The writes OpenEMR declines answer as it does. The other writes and Bulk Data export are not done |
| Database importer and verifier | Working, tried on test data, not yet on a real clinic's database |
| Audit logging and tamper report | Partly done |
| Web interface | Patient finder and demographics; encounters with vitals and SOAP notes; problems, medications, allergies and prescriptions; the calendar's day, week and month views; referrals and lab results. Booking appointments, writing prescriptions and documents are not done. Not yet something a clinic could work in |
| Billing claims, interoperability formats, quality measures, patient portal | Not started |

Known gaps in the standard API:

- Of OpenEMR's background services, only the email one does its work. The
  others answer `error` when asked to run.
- Documents stored in CouchDB are not supported.

The [task list](https://github.com/openemr-rust/openemr-rust/blob/main/tasks.md)
records what has been verified and how.

## How it is checked against OpenEMR

Requests are sent to a real PHP OpenEMR 8.6.0 in a container, and its
answers are recorded. The tests send the same requests to the Rust server
and fail on any difference that is not written down with its reason.
There are 1,889 recorded requests: 672 to the standard API, at least one
for each of its 100 routes, and 1,217 to the FHIR API.

This shows agreement only for the requests that were recorded, using
synthetic data. It is not proof that the two behave alike everywhere.

Every push also runs the unit and property tests, the tests against a
live PostgreSQL, browser tests of the web interface with accessibility
checks, fuzz targets for every parser of outside input, and the example
scripts against a running server.

## Try it

You need Rust, Git, and Podman or Docker.

```sh
git clone https://github.com/openemr-rust/openemr-rust
cd openemr-rust
podman compose up -d          # PostgreSQL 19 on 127.0.0.1:55419
export DB_URL=postgres://openemr:openemr@127.0.0.1:55419/openemr
cargo run -p openemr-server
curl http://localhost:1241/_health/ready
```

The [repository README](https://github.com/openemr-rust/openemr-rust/blob/main/README.md) explains how to create the
first user, build the web interface, and run the tests.

## Read more

- [Plan](https://github.com/openemr-rust/openemr-rust/blob/main/plan.md): goal, decisions, architecture, and phases
- [Specification](https://github.com/openemr-rust/openemr-rust/blob/main/spec/index.md): the requirements
- [Contributing](https://github.com/openemr-rust/openemr-rust/blob/main/CONTRIBUTING.md)
- [Security policy](https://github.com/openemr-rust/openemr-rust/blob/main/SECURITY.md)
- [AI statement](https://github.com/openemr-rust/openemr-rust/blob/main/AI_STATEMENT.md): how AI tools are used here

## License

GPL-3.0-or-later, the same license as OpenEMR.
