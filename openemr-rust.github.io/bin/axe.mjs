#!/usr/bin/env node
// Every page of the built site, checked with axe-core against WCAG 2.2 AA in
// the light and dark themes (W0.40). Serves build/ itself, so run it after
// `pnpm run build`. Exits 1 and lists each violation when there is any.
//
//   pnpm run build && pnpm run test:a11y

import AxeBuilder from '@axe-core/playwright';
import { chromium } from '@playwright/test';
import { preview } from 'vite';

const server = await preview({ preview: { port: 0, strictPort: false }, logLevel: 'silent' });
const base = server.resolvedUrls.local[0].replace(/\/$/, '');
const sitemap = await (await fetch(`${base}/sitemap.xml`)).text();
const paths = [...sitemap.matchAll(/<loc>([^<]+)<\/loc>/g)].map(([, loc]) => new URL(loc).pathname);

const browser = await chromium.launch();
const page = await (await browser.newContext()).newPage();
const failures = [];
for (const path of paths) {
	for (const theme of ['light', 'dark']) {
		await page.goto(base + path);
		await page.evaluate((name) => document.documentElement.setAttribute('data-theme', name), theme);
		const { violations } = await new AxeBuilder({ page })
			.withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
			.analyze();
		for (const v of violations) {
			failures.push(`${path} (${theme}) ${v.id}: ${v.help} — ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`);
		}
	}
}
await browser.close();
await new Promise((done) => server.httpServer.close(done));

console.log(`Checked ${paths.length} pages in 2 themes.`);
if (failures.length) {
	console.error(failures.join('\n'));
	process.exit(1);
}
