import { projectPages } from '#lib/docs.js';

export function load() {
	return { pages: projectPages.map(({ route, title, summary }) => ({ route, title, summary })) };
}
