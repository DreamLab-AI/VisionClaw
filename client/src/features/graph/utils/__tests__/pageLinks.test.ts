/** Which identifier names the public page: the authored slug before the vault path. */
import { describe, it, expect } from 'vitest';
import { nodePageUrl } from '../pageLinks';

const page = (slug: string) => `https://narrativegoldmine.com/page/${slug}`;

describe('nodePageUrl', () => {
  it('uses the authored slug when the vault identity differs from it', () => {
    expect(nodePageUrl({ label: '3D Asset', metadataId: '3D Asset', metadata: { slug: '3-d-asset' } })).toBe(page('3-d-asset'));
    expect(nodePageUrl({ label: 'X', metadata_id: 'field-notes/x', metadata: { slug: 'x' } })).toBe(page('x'));
  });

  it('falls back to the vault identity, then the IRI, then the label', () => {
    expect(nodePageUrl({ label: 'L', metadataId: 'Blockchain', metadata: { page_iri: 'urn:visionflow:page:other' } })).toBe(page('blockchain'));
    expect(nodePageUrl({ label: 'L', metadata: { page_iri: 'urn:visionflow:page:abc' } })).toBe(page('abc'));
    expect(nodePageUrl({ label: 'Robot Arm' })).toBe(page('robot-arm'));
    expect(nodePageUrl({})).toBeNull();
  });

  it('an explicit address wins', () => {
    expect(nodePageUrl({ metadata: { page_url: 'https://example.org/p', slug: 'x' } })).toBe('https://example.org/p');
  });
});
