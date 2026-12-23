// Tests for the link rewriting (node --test): every link inside a vendored
// document must land on a site page or on the file in the repository.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { contentPath, rewriteHref, routeFor } from './paths.js';
import { REPOSITORY } from './site.js';

test('a path resolves against the file the link is in', () => {
	assert.equal(contentPath('oauth2.md', 'spec/access/index.md'), 'spec/access/oauth2.md');
	assert.equal(contentPath('../api/index.md', 'spec/access/oauth2.md'), 'spec/api/index.md');
	assert.equal(contentPath('./x/../y.md', 'README.md'), 'y.md');
	assert.equal(contentPath('/spec/index.md', 'spec/ui/index.md'), 'spec/index.md');
	assert.equal(contentPath('../../../../x', 'spec/a/b.md'), 'x');
});

test('the spec and the project documents have routes', () => {
	assert.equal(routeFor('spec/index.md'), '/spec/');
	assert.equal(routeFor('spec'), '/spec/');
	assert.equal(routeFor('spec/api/index.md'), '/spec/api/');
	assert.equal(routeFor('spec/api/'), '/spec/api/');
	assert.equal(routeFor('spec/access/oauth2.md'), '/spec/access/oauth2/');
	assert.equal(routeFor('README.md'), '/project/readme/');
	assert.equal(routeFor('CODE_OF_CONDUCT.md'), '/project/code_of_conduct/');
	assert.equal(routeFor('CHANGELOG.md'), '/project/changelog/');
});

test('anything else has no route', () => {
	for (const path of ['examples/fhir-patient.sh', 'LICENSE', 'openemr-server/src/api.rs', 'spec/../x.md', 'docs/a.md']) {
		assert.equal(routeFor(path), null, path);
	}
});

test('links to published pages become site routes, with their anchor', () => {
	assert.equal(rewriteHref('spec/api/index.md#ap6', 'README.md'), '/spec/api/#ap6');
	assert.equal(rewriteHref('../index.md', 'spec/ui/index.md'), '/spec/');
	assert.equal(rewriteHref('CONTRIBUTING.md', 'README.md'), '/project/contributing/');
});

test('links to other files go to the repository on GitHub', () => {
	assert.equal(
		rewriteHref('examples/fhir-patient.sh', 'README.md'),
		`${REPOSITORY}/blob/main/examples/fhir-patient.sh`
	);
	assert.equal(rewriteHref('openemr-web', 'README.md'), `${REPOSITORY}/tree/main/openemr-web`);
	assert.equal(rewriteHref('openemr-db/.sqlx/', 'README.md'), `${REPOSITORY}/tree/main/openemr-db/.sqlx`);
	assert.equal(rewriteHref('../../LICENSE', 'spec/api/index.md'), `${REPOSITORY}/blob/main/LICENSE`);
	// A spec page that is not published goes to GitHub too.
	assert.equal(
		rewriteHref('spec/gone.md', 'README.md', () => false),
		`${REPOSITORY}/blob/main/spec/gone.md`
	);
});

test('outside links and anchors are left alone', () => {
	for (const href of ['https://example.org/a', 'mailto:a@example.org', '//cdn.example/x', '#local', '', undefined]) {
		assert.equal(rewriteHref(href, 'README.md'), href);
	}
});
