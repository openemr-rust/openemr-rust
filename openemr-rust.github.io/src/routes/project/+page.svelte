<script>
	import ArticleLayout from '#lib/lily/components/ArticleLayout.svelte';
	import BreadcrumbNav from '#lib/lily/components/BreadcrumbNav.svelte';
	import BreadcrumbList from '#lib/lily/components/BreadcrumbList.svelte';
	import BreadcrumbListItem from '#lib/lily/components/BreadcrumbListItem.svelte';
	import { SITE_NAME, SITE_URL } from '#lib/site.js';

	let { data } = $props();

	const description = 'The documents that say how the project is planned, run, and joined.';
</script>

<svelte:head>
	<title>Project — {SITE_NAME}</title>
	<meta name="description" content={description} />
	<link rel="canonical" href={`${SITE_URL}/project/`} />
	<meta property="og:title" content={`Project — ${SITE_NAME}`} />
	<meta property="og:description" content={description} />
	<meta property="og:type" content="website" />
	<meta property="og:url" content={`${SITE_URL}/project/`} />
</svelte:head>

<BreadcrumbNav label="Breadcrumb" class="doc-breadcrumb">
	<BreadcrumbList>
		<BreadcrumbListItem><a href="/">Overview</a></BreadcrumbListItem>
		<BreadcrumbListItem current>Project</BreadcrumbListItem>
	</BreadcrumbList>
</BreadcrumbNav>

<ArticleLayout label="Project" class="prose">
	<h1>Project</h1>
	<p>{description}</p>
	<table>
		<thead>
			<tr>
				<th scope="col">Document</th>
				<th scope="col">What it says</th>
			</tr>
		</thead>
		<tbody>
			{#each data.pages as doc (doc.route)}
				<tr>
					<th scope="row"><a href={doc.route}>{doc.title}</a></th>
					<td>{doc.summary}</td>
				</tr>
			{/each}
		</tbody>
	</table>
</ArticleLayout>
