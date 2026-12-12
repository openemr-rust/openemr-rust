import { projectPages, specPages } from '#lib/docs.js';
import { REPOSITORY, SITE_NAME, SITE_URL } from '#lib/site.js';

export const prerender = true;

// The llms.txt convention (https://llmstxt.org/): a title, a one-line
// summary, then the site's pages as Markdown link lists, each with the
// summary the page's own first paragraph gives. Built from the same
// content as the pages, so it cannot fall out of step with them.
const line = ({ route, title, summary }) =>
	`- [${title}](${SITE_URL}${route})${summary ? `: ${summary}` : ''}`;

export function GET() {
	const body = [
		`# ${SITE_NAME}`,
		'',
		'> A rewrite of the OpenEMR electronic medical record in Rust, written to a normative specification and checked against PHP OpenEMR. Research work in progress: not certified, and not for real patient data. Not affiliated with the OpenEMR project or the OpenEMR Foundation.',
		'',
		`The source is at ${REPOSITORY}; every page here renders a Markdown file from it.`,
		'',
		'## Specification',
		'',
		...specPages.map(line),
		'',
		'## Project',
		'',
		...projectPages.map(line),
		''
	].join('\n');
	return new Response(body, { headers: { 'content-type': 'text/plain; charset=utf-8' } });
}
