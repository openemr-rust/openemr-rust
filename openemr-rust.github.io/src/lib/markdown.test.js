// Tests for the Markdown rendering (node --test).

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { renderMarkdown, summarize } from './markdown.js';
import { REPOSITORY } from './site.js';

const render = (markdown, file = 'spec/api/index.md') => renderMarkdown(markdown, { file });

test('the first top heading is the title, and has no self-anchor', () => {
	const page = render('# API\n\n## Routes\n\n# Later');
	assert.equal(page.title, 'API');
	assert.match(page.html, /<h1 id="api">API<\/h1>/);
	assert.match(page.html, /<h2 id="routes">Routes<a class="heading-anchor" href="#routes"/);
});

test('second and third level headings are listed, with unique ids', () => {
	const page = render('# T\n\n## Same\n\n### Same\n\n#### Deep\n\n## `Code` *and* text');
	assert.deepEqual(page.headings, [
		{ depth: 2, id: 'same', text: 'Same' },
		{ depth: 3, id: 'same-1', text: 'Same' },
		{ depth: 2, id: 'code-and-text', text: 'Code and text' }
	]);
});

test('a heading with markup is named in plain text in its anchor label', () => {
	const page = render('## A "quoted" <b>&</b> name');
	assert.match(page.html, /aria-label="Link to “A &quot;quoted&quot; &amp; name”"/);
});

test('links are rewritten; outside ones open without a referrer', () => {
	const page = render('[spec](../index.md) [code](../../openemr-server/src/api.rs) [out](https://example.org "T")');
	assert.match(page.html, /<a href="\/spec\/">spec<\/a>/);
	assert.ok(page.html.includes(`<a href="${REPOSITORY}/blob/main/openemr-server/src/api.rs" rel="noopener noreferrer">code</a>`));
	assert.match(page.html, /<a href="https:\/\/example.org" title="T" rel="noopener noreferrer">out<\/a>/);
});

test('code is escaped and keeps its language', () => {
	const page = render('```sh extra\necho "<a>" && true\n```');
	assert.match(page.html, /<pre tabindex="0"><code class="language-sh">echo "&lt;a&gt;" &amp;&amp; true<\/code><\/pre>/);
	assert.match(render('```\nx\n```').html, /<pre tabindex="0"><code>x<\/code><\/pre>/);
});

test('task boxes are named, and tables can take focus', () => {
	const page = render('- [x] done\n- [ ] open\n\n| a | b |\n| - | - |\n| 1 | 2 |');
	assert.match(page.html, /<input type="checkbox" disabled checked aria-label="Done">/);
	assert.match(page.html, /<input type="checkbox" disabled aria-label="Not done">/);
	assert.match(page.html, /<table tabindex="0">/);
});

test('the summary is the first real paragraph, joined and plain', () => {
	const markdown = [
		'# Title',
		'',
		'> A note.',
		'',
		'- a list item that is long enough to count',
		'',
		'Short.',
		'',
		'The [first](x.md) real paragraph, *hard-wrapped*',
		'across `two` lines.',
		'',
		'Another paragraph.'
	].join('\n');
	assert.equal(summarize(markdown), 'The first real paragraph, hard-wrapped across two lines.');
});

test('a paragraph wholly in bold or italics is a label, not the summary', () => {
	const markdown = '# AI statement\n\n**Effective 2026-12-07.**\n\n_A note in italics only, long enough._\n\nThis covers the use of AI tools, and *this* counts.';
	assert.equal(summarize(markdown), 'This covers the use of AI tools, and this counts.');
});

test('a long summary is cut at 300 characters with an ellipsis', () => {
	const summary = summarize('word '.repeat(100));
	assert.equal(summary.length, 298);
	assert.ok(summary.endsWith('…'));
	assert.equal(summarize('# Only a heading'), '');
});
