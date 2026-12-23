/**
 * Canonical narrativegoldmine page URLs for graph nodes.
 *
 * The site is a path-routed SPA (`/page/:pageName`, BrowserRouter with the
 * gh-pages 404 redirect trick) whose PageView resolves `:pageName` against
 * the slug-keyed `api/pages/<slug>.json`. Slugs are authored per page
 * (vc:slug in the corpus JSON-LD) and are NOT always derivable from the
 * label ("3D Asset" → "3-d-asset", "2D LiDAR" → "2-d-li-dar"), so prefer
 * the server-provided identifiers: `metadata.slug` is the authored slug, and
 * `page_iri`/`class_iri` (`urn:visionflow:page:<slug>`) end with one. A corpus
 * node's `metadataId` is its vault path without `.md`, which matches the slug
 * only for simply named pages, so it is used when no slug was sent. The
 * slugified label is a last-resort fallback that matches the pipeline's
 * slugify for simple titles. The legacy `#/page/<Title>` hash route
 * predates the path router and no longer resolves.
 */

const PAGE_BASE = 'https://narrativegoldmine.com/page/';

/** Pipeline-compatible slugify: `re.sub(r'[^a-z0-9]+', '-', s.lower()).strip('-')` */
export function slugifyLabel(label: string): string {
  return label
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
}

interface PageLinkSource {
  label?: string;
  metadataId?: string;
  metadata_id?: string;
  metadata?: Record<string, unknown> | null;
}

/**
 * Resolve a node to the bare narrativegoldmine page slug (the `api/pages/<slug>`
 * key), or null when nothing identifies the page. Only a user's click may send the
 * result anywhere: it falls back to the node's label, which can be private.
 */
function nodePageSlug(node: PageLinkSource): string | null {
  const meta = (node.metadata ?? {}) as Record<string, unknown>;

  const iri = (meta.page_iri ?? meta.class_iri) as string | undefined;
  const identifier =
    (meta.slug as string | undefined) ??
    node.metadataId ??
    node.metadata_id ??
    (iri && iri.includes(':') ? iri.slice(iri.lastIndexOf(':') + 1) : undefined) ??
    node.label;

  // Same normalisation as nodePageUrl: slugifyLabel is idempotent on real slugs
  // and repairs title-shaped metadataIds ("Blockchain" → "blockchain").
  const slug = identifier ? slugifyLabel(identifier) : undefined;
  return slug ? slug : null;
}

/** Resolve a node to its narrativegoldmine page URL, or null when nothing
 *  identifies the page. Explicit metadata URLs always win. */
export function nodePageUrl(node: PageLinkSource): string | null {
  const meta = (node.metadata ?? {}) as Record<string, unknown>;

  const explicit = (meta.page_url ?? meta.pageUrl ?? meta.url) as string | undefined;
  if (explicit) return explicit;

  // Some populations carry a title-shaped metadataId ("Blockchain" from the
  // file stem) rather than the kebab slug. slugifyLabel is idempotent on
  // real slugs ("modular-blockchain" → itself), so normalising every
  // identifier is safe and repairs the title-shaped ones.
  const slug = nodePageSlug(node);
  return slug ? `${PAGE_BASE}${encodeURIComponent(slug)}` : null;
}
