// Every link in the published documents leads somewhere (node --test): to a
// page this site publishes, or to a file or directory in the repository.

import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { Marked } from 'marked';
import { rewriteHref, routeFor } from './paths.js';
import { REPOSITORY } from './site.js';

const site = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const content = join(site, 'content');
const repository = resolve(process.env.OPENEMR_RUST ?? join(site, '..'));

const files = (dir) =>
	readdirSync(dir, { withFileTypes: true }).flatMap((entry) =>
		entry.isDirectory() ? files(join(dir, entry.name)) : entry.name.endsWith('.md') ? [join(dir, entry.name)] : []
	);
const documents = files(content).map((file) => relative(content, file));
const published = (path) => documents.includes(path);
const routes = new Set(documents.map(routeFor));

/** The hrefs of a Markdown document's links, as marked reads them. */
function hrefs(markdown) {
	const found = [];
	new Marked({ gfm: true, walkTokens: (token) => token.type === 'link' && found.push(token.href) }).parse(markdown);
	return found;
}

test('every link leads to a published page or a file in the repository', () => {
	const broken = [];
	for (const document of documents) {
		for (const href of hrefs(readFileSync(join(content, document), 'utf8'))) {
			const target = rewriteHref(href, document, published);
			if (target.startsWith('/')) {
				const route = target.replace(/#.*$/, '');
				if (!routes.has(route)) broken.push(`${document}: ${href} -> ${route}`);
			} else if (/^\/(blob|tree)\/main\//.test(target.slice(REPOSITORY.length)) && target.startsWith(REPOSITORY)) {
				// A file of this repository, not a CI run or another page of GitHub's.
				const path = decodeURIComponent(target.slice(REPOSITORY.length).replace(/^\/(blob|tree)\/main\//, '').replace(/[#?].*$/, ''));
				if (!existsSync(join(repository, path))) broken.push(`${document}: ${href} -> ${path}`);
			}
		}
	}
	assert.deepEqual(broken, []);
});
