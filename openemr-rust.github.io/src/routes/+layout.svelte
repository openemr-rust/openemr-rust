<script>
	import { page } from '$app/state';
	import SkipLink from '#lib/lily/components/SkipLink.svelte';
	import Header from '#lib/lily/components/Header.svelte';
	import Footer from '#lib/lily/components/Footer.svelte';
	import ThemePicker from '#lib/lily/helpers/ThemePicker.svelte';
	import TextSizePicker from '#lib/lily/helpers/TextSizePicker.svelte';
	import { REPOSITORY, SITE_NAME, THEMES, THEME_LABELS } from '#lib/site.js';
	import '../styles/site.css';

	let { children } = $props();

	const links = [
		{ href: '/', label: 'Overview' },
		{ href: '/spec/', label: 'Specification' },
		{ href: '/project/', label: 'Project' }
	];

	// A section link stays current for every page beneath it.
	const current = (href) => {
		const path = page.url.pathname;
		if (href === '/') return path === '/' ? 'page' : undefined;
		return path === href || path.startsWith(href) ? 'page' : undefined;
	};
</script>

<SkipLink href="#main" label="Skip to main content" />

<Header label="Site header" class="site-header">
	<div class="site-header-inner">
		<a class="site-brand" href="/">
			<img src="/icon.svg" alt="" aria-hidden="true" width="32" height="32" />
			<span>{SITE_NAME}</span>
		</a>
		<nav class="site-nav" aria-label="Main">
			{#each links as link (link.href)}
				<a href={link.href} aria-current={current(link.href)}>{link.label}</a>
			{/each}
			<a href={REPOSITORY}>GitHub</a>
		</nav>
		<div class="site-tools">
			<TextSizePicker
				label="Text size"
				sizes={['small', 'medium', 'large', 'x-large']}
				storageKey="openemr-rust-text-size"
			/>
			<ThemePicker
				label="Theme"
				themesUrl="/themes/"
				themes={THEMES}
				themeLabels={THEME_LABELS}
				storageKey="openemr-rust-theme"
				detectFromSystem
			/>
		</div>
	</div>
</Header>

<main id="main" class="site-main">
	{@render children()}
</main>

<Footer label="Site footer" class="site-footer">
	<div class="site-footer-inner">
		<p>
			<em>{SITE_NAME}</em> — a rewrite of OpenEMR in Rust. Research work in progress: not certified
			and not for real patient data. Licensed GPL-3.0. Built with the
			<a href="https://github.com/LilyDesignSystem">Lily Design System</a>. Not affiliated with,
			endorsed by, or supported by the OpenEMR project or the
			<a href="https://www.open-emr.org/">OpenEMR</a> Foundation.
		</p>
		<div class="site-footer-links">
			<a href={REPOSITORY}>GitHub</a>
			<a href="/spec/">Specification</a>
			<a href="/project/">Project</a>
		</div>
	</div>
</Footer>
