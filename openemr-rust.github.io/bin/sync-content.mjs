#!/usr/bin/env node
// Vendor the project's Markdown into content/ so this site builds standalone.
//
// The repository is the source of truth. This site renders it; it never
// edits it. Every file is copied verbatim to the same relative path, so a
// page here and the file a reader sees on GitHub are the same document.
//
// Source, overridable so CI can check out the repository anywhere:
//   $OPENEMR_RUST  else the parent directory ..
//
// Run after the documentation changes:  pnpm run sync

import { cp, mkdir, rm, readdir } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { PROJECT_DOCUMENTS } from '../src/lib/paths.js';

const siteRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const root = resolve(process.env.OPENEMR_RUST ?? join(siteRoot, '..'));

if (!existsSync(join(root, 'spec', 'index.md'))) {
	console.error(`Missing checkout at ${root}. Set OPENEMR_RUST=/path/to/openemr-rust`);
	process.exit(1);
}

const contentDir = join(siteRoot, 'content');
await rm(contentDir, { recursive: true, force: true });

let count = 0;
const copy = async (path) => {
	await mkdir(dirname(join(contentDir, path)), { recursive: true });
	await cp(join(root, path), join(contentDir, path));
	count += 1;
};

for (const file of PROJECT_DOCUMENTS) {
	if (existsSync(join(root, file))) await copy(file);
	else console.warn(`skip (missing): ${file}`);
}

// The whole specification, every Markdown file at any depth.
const walk = async (dir) => {
	for (const entry of (await readdir(dir, { withFileTypes: true })).sort((a, b) =>
		a.name.localeCompare(b.name)
	)) {
		const path = join(dir, entry.name);
		if (entry.isDirectory()) await walk(path);
		else if (entry.name.endsWith('.md')) await copy(relative(root, path));
	}
};
await walk(join(root, 'spec'));

console.log(`Synced ${count} files from ${root}.`);
