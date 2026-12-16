// Mapping between vendored content files and site routes.
//
// content/ mirrors the repository: `content/spec/api/index.md` is the
// repository's `spec/api/index.md`. So a link inside a vendored file
// resolves against the repository's own layout, and only the last step,
// from a repository path to a site route, is this site's.

import { REPOSITORY } from './site.js';

/** The project documents at the repository root that the site publishes. */
export const PROJECT_DOCUMENTS = [
	'README.md',
	'plan.md',
	'tasks.md',
	'CHANGELOG.md',
	'AGENTS.md',
	'CONTRIBUTING.md',
	'GOVERNANCE.md',
	'SECURITY.md',
	'AI_STATEMENT.md',
	'CODE_OF_CONDUCT.md'
];

/** Normalize a relative or absolute href against the file that contains it. */
export function contentPath(href, fromFile) {
	const from = fromFile.includes('/') ? fromFile.slice(0, fromFile.lastIndexOf('/')) : '';
	const segments = href.startsWith('/')
		? href.slice(1).split('/')
		: [...from.split('/'), ...href.split('/')];
	const out = [];
	for (const segment of segments) {
		if (segment === '' || segment === '.') continue;
		if (segment === '..') out.pop();
		else out.push(segment);
	}
	return out.join('/');
}

/**
 * Site route for a repository path, or null when the site does not publish it.
 *
 * - `spec/index.md` and `spec/<dir>/index.md` are directory pages:
 *   `/spec/`, `/spec/<dir>/`.
 * - Any other `spec/**\/<name>.md` is `/spec/**\/<name>/`.
 * - A project document at the root is `/project/<name, lower case>/`.
 * - A directory link (`spec/api`, `spec/api/`) is its index page.
 */
export function routeFor(path) {
	const clean = path.replace(/\/+$/, '');
	if (PROJECT_DOCUMENTS.includes(clean)) {
		return `/project/${clean.replace(/\.md$/, '').toLowerCase()}/`;
	}
	if (clean === 'spec') return '/spec/';
	if (!/^spec\/[\w./-]+$/.test(clean) || clean.includes('..')) return null;
	if (!clean.endsWith('.md')) return `/${clean}/`;
	const stem = clean.replace(/\.md$/, '');
	return stem.endsWith('/index') ? `/${stem.slice(0, -'index'.length)}` : `/${stem}/`;
}

/**
 * Rewrite a Markdown link into a site link.
 *
 * External links and in-page anchors are left untouched. A link to a page
 * this site publishes becomes a site route; a link to anything else (source
 * code, an example, the licence) becomes a link to that file on GitHub,
 * because a relative path means nothing at a site URL.
 *
 * @param {string} href as written in the Markdown
 * @param {string} fromFile the repository path of the file the link is in
 * @param {(path: string) => boolean} [published] whether a content path exists
 */
export function rewriteHref(href, fromFile, published = () => true) {
	if (!href) return href;
	if (/^[a-z][a-z0-9+.-]*:/i.test(href) || href.startsWith('//') || href.startsWith('#')) return href;

	const hashAt = href.indexOf('#');
	const hash = hashAt === -1 ? '' : href.slice(hashAt);
	const target = hashAt === -1 ? href : href.slice(0, hashAt);
	if (!target) return href;

	const path = contentPath(target, fromFile);
	const route = routeFor(path);
	const exists = published(path) || published(`${path.replace(/\/+$/, '')}/index.md`);
	if (route && exists) return route + hash;

	// A link ending in / is a directory; a file has an extension, or is
	// named in capitals as LICENSE is.
	const file = !target.endsWith('/') && /\.[\w]+$|(^|\/)[A-Z][A-Z0-9_]*$/.test(path);
	const kind = file ? 'blob' : 'tree';
	return `${REPOSITORY}/${kind}/main/${path}${hash}`;
}
