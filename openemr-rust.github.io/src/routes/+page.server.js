import { projectPages, specPages } from '#lib/docs.js';

const card = ({ route, title, summary }) => ({ route, title, summary });

export function load() {
	return {
		// Each area of the specification has its own index page; those are
		// the cards. The root page and loose pages are linked separately.
		areas: specPages.filter(({ file }) => /^spec\/[^/]+\/index\.md$/.test(file)).map(card),
		project: projectPages.map(card),
		specCount: specPages.length
	};
}
