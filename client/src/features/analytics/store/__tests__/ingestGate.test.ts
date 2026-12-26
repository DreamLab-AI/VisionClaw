/**
 * ADR-2189 retired qualityGates.showClusters / showCommunities. showClusters
 * defaulted on, and that alone kept analytics ingestion live for the ADR-2186
 * label budget (ranked by centrality) and the ADR-2184 explore encodings. The
 * gate now names those consumers, so retiring the toggles stops nothing.
 */
import { describe, it, expect, beforeEach } from 'vitest';
import { nodeAnalyticsStore } from '../nodeAnalyticsStore';
import { useSettingsStore } from '../../../../store/settingsStore';
import type { BinaryNodeData } from '../../../../types/binaryProtocol';

const frame = [{ nodeId: 1, centrality: 0.5, clusterId: 2 } as unknown as BinaryNodeData];

function setSettings(patch: Record<string, unknown>) {
  useSettingsStore.setState({ settings: patch } as never);
}

beforeEach(() => nodeAnalyticsStore.clear());

describe('analytics ingestion gate without the retired cluster toggles', () => {
  it('ingests for the label budget by default (no quality gates set)', () => {
    setSettings({ visualisation: {} });
    nodeAnalyticsStore.ingest(frame);
    expect(nodeAnalyticsStore.getIndexedBuffer(new Map([['1', 0]]))).not.toBeNull();
  });

  it('ingests for an explore colour-by column even with the label budget at 0', () => {
    setSettings({ visualisation: { graphView: { labels: { budget: 0 }, explore: { colorBy: 'community' } } } });
    nodeAnalyticsStore.ingest(frame);
    expect(nodeAnalyticsStore.getIndexedBuffer(new Map([['1', 0]]))).not.toBeNull();
  });

  it('skips the scan when no consumer is on', () => {
    setSettings({ visualisation: { graphView: { labels: { budget: 0 }, explore: { colorBy: 'scheme', sizeBy: 'none' } } } });
    nodeAnalyticsStore.ingest(frame);
    expect(nodeAnalyticsStore.getIndexedBuffer(new Map([['1', 0]]))).toBeNull();
  });
});

describe('what a position frame changes', () => {
  const map = new Map([['1', 0], ['2', 1]]);
  const of = (id: number, more: Record<string, number>) => ({ nodeId: id, centrality: 0.5, clusterId: 2, ...more }) as unknown as BinaryNodeData;
  beforeEach(() => { setSettings({ visualisation: {} }); nodeAnalyticsStore.ingest([of(1, {}), of(2, {})]); });

  it('keeps the buffer when the values are the ones it has', () => {
    const buf = nodeAnalyticsStore.getIndexedBuffer(map);
    nodeAnalyticsStore.ingest([of(1, {}), of(2, {})]);
    expect(nodeAnalyticsStore.getIndexedBuffer(map)).toBe(buf);
  });

  it.each([['clusterId', 3, 0], ['anomalyScore', 0.25, 1], ['communityId', 7, 2], ['centrality', 0.75, 3], ['ssspDistance', 4, 4]])(
    'makes a new one when %s of one node changes', (field, value, offset) => {
      const buf = nodeAnalyticsStore.getIndexedBuffer(map);
      nodeAnalyticsStore.ingest([of(1, {}), of(2, { [field]: value })]);
      const now = nodeAnalyticsStore.getIndexedBuffer(map)!;
      expect(now).not.toBe(buf);
      expect(now[5 + offset]).toBe(value);
    });

  it('makes a new one when the first of two changes and the second does not', () => {
    const buf = nodeAnalyticsStore.getIndexedBuffer(map);
    nodeAnalyticsStore.ingest([of(1, { communityId: 7 }), of(2, {})]);
    expect(nodeAnalyticsStore.getIndexedBuffer(map)).not.toBe(buf);
  });

  it('makes a new one when a node arrives', () => {
    const three = new Map([...map, ['3', 2]]);
    const buf = nodeAnalyticsStore.getIndexedBuffer(three);
    nodeAnalyticsStore.ingest([of(3, { centrality: 0, clusterId: 0 })]);
    expect(nodeAnalyticsStore.getIndexedBuffer(three)).not.toBe(buf);
  });
});
