// The documentation set, read from the vendored Markdown in content/.
//
// Everything here runs at build time only: it is imported from *.server.js
// modules, so neither the Markdown nor the renderer reaches the browser.

import { renderMarkdown, summarize } from './markdown.js';
import { PROJECT_DOCUMENTS, routeFor } from './paths.js';

const raw = import.meta.glob('/content/**/*.md', {
	eager: true,
	query: '?raw',
	import: 'default'
});

/** @type {Record<string, string>} repository path -> Markdown source */
const sources = Object.fromEntries(
	Object.entries(raw).map(([key, value]) => [key.replace('/content/', ''), value])
);

const published = (path) => path in sources;

const firstHeading = (markdown) => {
	const match = /^#\s+(.+)$/m.exec(markdown);
	return match ? match[1].replace(/`/g, '').trim() : '';
};

// Most specification pages open with the same register line ("Normative.
// Prefix AP6 (registered in ../index.md).") before saying what they cover;
// a card shows what the page covers.
const REGISTER_LINE = /^Normative\.\s+Prefix\s+\S+\s+\(registered in [^)]*\)\.\s*/;

const entry = (file) => ({
	file,
	route: /** @type {string} */ (routeFor(file)),
	title: firstHeading(sources[file]) || file,
	summary: summarize(sources[file]).replace(REGISTER_LINE, '')
});

/**
 * The specification in reading order: the root first, then each area's
 * index followed by that area's other pages, then the loose pages.
 */
export const specPages = Object.keys(sources)
	.filter((file) => file.startsWith('spec/'))
	.sort((a, b) => {
		const rank = (file) => {
			if (file === 'spec/index.md') return 0;
			return file.split('/').length > 2 ? 1 : 2;
		};
		const key = (file) => file.replace(/\/index\.md$/, '/');
		return rank(a) - rank(b) || key(a).localeCompare(key(b));
	})
	.map(entry);

/** The project documents, in the order paths.js lists them. */
export const projectPages = PROJECT_DOCUMENTS.filter(published).map(entry);

/** Every route this site publishes from content, in prerender order. */
export function routes() {
	return [...specPages, ...projectPages].map(({ file, route }) => ({ file, route }));
}

/** Previous/next within a page's own sequence. */
function siblings(route) {
	for (const sequence of [specPages, projectPages]) {
		const index = sequence.findIndex((candidate) => candidate.route === route);
		if (index === -1) continue;
		const at = (offset) => {
			const found = sequence[index + offset];
			return found ? { title: found.title, route: found.route } : null;
		};
		return { previous: at(-1), next: at(1) };
	}
	return { previous: null, next: null };
}

/** Which section a file belongs to, for the breadcrumb. */
function section(file) {
	return file.startsWith('spec/')
		? { label: 'Specification', route: '/spec/' }
		: { label: 'Project', route: '/project/' };
}

/**
 * Render one document for a page load.
 *
 * @param {string} route e.g. "/spec/api/"
 */
export function document(route) {
	const found = routes().find((candidate) => candidate.route === route);
	if (!found) return null;

	const rendered = renderMarkdown(sources[found.file], { file: found.file, published });
	const { previous, next } = siblings(route);

	return {
		route,
		file: found.file,
		title: rendered.title || found.file,
		summary: rendered.summary,
		html: rendered.html,
		headings: rendered.headings,
		section: section(found.file),
		previous,
		next
	};
}
