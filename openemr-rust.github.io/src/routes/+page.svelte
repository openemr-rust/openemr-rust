<script>
	import Card from '#lib/lily/components/Card.svelte';
	import { REPOSITORY, SITE_NAME, SITE_URL } from '#lib/site.js';

	/** The scripts in examples/, each a client of the running server. */
	const examples = [
		{
			file: 'session-api.sh',
			title: 'Sign in and read',
			summary: 'A session and its form token, then the standard API and FHIR, then sign out.'
		},
		{
			file: 'fhir-patient.sh',
			title: 'One patient through FHIR',
			summary: 'The capability statement, a patient search, and that patient’s record, as counts.'
		},
		{
			file: 'standard-api-write.sh',
			title: 'Write through the API',
			summary: 'A synthetic patient, a problem added and deleted, an encounter and its vitals.'
		},
		{
			file: 'oauth-public-client.sh',
			title: 'A SMART app’s sign-in',
			summary: 'Register a public client, authorize with PKCE, exchange the code, refresh the token.'
		}
	];

	/** The crates on crates.io, each at the same version (CHANGELOG.md). */
	const crates = [
		{ name: 'openemr-core', summary: 'Domain rules with no input or output: access decisions, SMART scopes, consent.' },
		{ name: 'openemr-auth', summary: 'Passwords, second factors, encrypted values and signing keys, as OpenEMR makes them.' },
		{ name: 'openemr-schema', summary: 'PostgreSQL DDL generated from OpenEMR’s MySQL database.sql.' },
		{ name: 'openemr-db', summary: 'The migrations, the queries behind both APIs, and the audit log.' },
		{ name: 'openemr-migrate', summary: 'Copies an OpenEMR 8.6.0 database into PostgreSQL, then verifies the copy.' },
		{ name: 'openemr-server', summary: 'The HTTP service: sign-in, OAuth 2 and SMART, the REST and FHIR APIs.' }
	];

	/** What CI runs on every push (.github/workflows/ci.yml). */
	const checks = [
		'Formatting, Clippy at pedantic, and the documentation build, with warnings as errors.',
		'The unit, documentation and property tests, then the live tests against PostgreSQL 19 and MariaDB.',
		'The committed query cache checked against the schema.',
		'The browser app in Chromium against the real server, with axe-core for WCAG 2.2 AA.',
		'This site: every link reaches a page or a file, and every page passes axe-core in both themes.',
		'Fuzz targets for every parser of outside input, under libFuzzer.',
		'Every example script against a server on a fresh database.',
		'Shellcheck, and cargo-deny for licences and advisories.'
	];
	const CI_RUN = 'https://github.com/openemr-rust/openemr-rust/actions/runs/49418792495';

	let { data } = $props();

	const description =
		'A rewrite of the OpenEMR electronic medical record in Rust, written to a normative ' +
		'specification and checked against PHP OpenEMR itself. Research work in progress.';
</script>

<svelte:head>
	<title>{SITE_NAME} — a rewrite of OpenEMR in Rust</title>
	<meta name="description" content={description} />
	<link rel="canonical" href={`${SITE_URL}/`} />
	<meta property="og:title" content={SITE_NAME} />
	<meta property="og:description" content={description} />
	<meta property="og:type" content="website" />
	<meta property="og:url" content={`${SITE_URL}/`} />
</svelte:head>

<section class="hero">
	<h1 class="hero-headline">OpenEMR, in Rust</h1>
	<p class="hero-lede">{description}</p>
	<p class="hero-body">
		<a href="https://www.open-emr.org/">OpenEMR</a> is a widely used open-source electronic medical
		record and practice management system, written in PHP. This project reimplements it in Rust over
		PostgreSQL: the same data, the same APIs, the same rules for who may see what. Every requirement
		names the PHP file it comes from, and a golden-response harness replays requests against PHP
		OpenEMR to prove the answers match, or says where and why they differ.
	</p>
	<div class="hero-actions">
		<a class="button-primary" href="/spec/">Read the specification</a>
		<a class="button-secondary" href="/project/readme/">Build and run it</a>
	</div>
</section>

<section class="section" aria-labelledby="warning-heading">
	<h2 id="warning-heading">Not for real patients</h2>
	<p class="section-lede">
		This is research software. It is <strong>not certified</strong>, not in production use, and
		<strong>not for real patient data</strong>. Passing a test tool is not ONC certification. The
		project is independent: it is not affiliated with, endorsed by, or supported by the OpenEMR
		project or the OpenEMR Foundation. "OpenEMR" names the software it reimplements.
	</p>
</section>

<section class="section" aria-labelledby="areas-heading">
	<h2 id="areas-heading">The specification, by area</h2>
	<p class="section-lede">
		The specification is the source of truth: code, tests and these pages follow it. Each area below
		is one part of it, with numbered requirements that the tests cite. There are {data.specCount}
		pages in all; <a href="/spec/">the specification's root</a> says how they fit together.
	</p>
	<div class="card-grid">
		{#each data.areas as area (area.route)}
			<Card class="doc-card" heading={area.title} headingLevel={3} href={area.route}>
				<p>{area.summary}</p>
			</Card>
		{/each}
	</div>
</section>

<section class="section" aria-labelledby="examples-heading">
	<h2 id="examples-heading">Examples</h2>
	<p class="section-lede">
		Shell scripts that call a running server, using only curl and jq (and openssl for PKCE). Each
		prints counts and identifiers, never patient data; the README says how to run them, and CI runs
		every one against a server on a fresh database.
	</p>
	<div class="card-grid">
		{#each examples as example (example.file)}
			<Card
				class="doc-card"
				heading={example.title}
				headingLevel={3}
				href={`${REPOSITORY}/blob/main/examples/${example.file}`}
			>
				<p>{example.summary}</p>
			</Card>
		{/each}
	</div>
</section>

<section class="section" aria-labelledby="crates-heading">
	<h2 id="crates-heading">Crates</h2>
	<p class="section-lede">
		Each part is a crate on crates.io, released together at one version
		(<a href="/project/changelog/">the changelog</a>). The interfaces change with the application,
		so depend on them only at an exact version. Each card opens the crate's API documentation.
	</p>
	<div class="card-grid">
		{#each crates as crate (crate.name)}
			<Card
				class="doc-card"
				heading={crate.name}
				headingLevel={3}
				href={`https://docs.rs/${crate.name}`}
			>
				<p>{crate.summary}</p>
			</Card>
		{/each}
	</div>
</section>

<section class="section" aria-labelledby="checks-heading">
	<h2 id="checks-heading">How it is checked</h2>
	<p class="section-lede">
		Every push runs the same checks, which
		<a href="/project/contributing/">the contributing guide</a> lists for running locally; for
		example <a href={CI_RUN}>this run</a>.
	</p>
	<ul class="check-list">
		{#each checks as check (check)}
			<li>{check}</li>
		{/each}
	</ul>
</section>

<section class="section" aria-labelledby="project-heading">
	<h2 id="project-heading">The project</h2>
	<p class="section-lede">
		How the work is planned, what is left, and how to take part. The code is GPL-3.0, as OpenEMR's
		is, at <a href={REPOSITORY}>openemr-rust on GitHub</a>.
	</p>
	<div class="card-grid">
		{#each data.project as doc (doc.route)}
			<Card class="doc-card" heading={doc.title} headingLevel={3} href={doc.route}>
				<p>{doc.summary}</p>
			</Card>
		{/each}
	</div>
</section>
