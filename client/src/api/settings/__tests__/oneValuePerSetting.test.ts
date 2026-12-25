/**
 * ADR-2272: what is drawn for a stored value before and after its unit changed.
 * The `was` functions are the client's formulas as they stood before.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';

const get = vi.fn();
const put = vi.fn();
vi.mock('../../../services/api/UnifiedApiClient', () => ({
  unifiedApiClient: { get: (...a: unknown[]) => get(...a), put: (...a: unknown[]) => put(...a) },
}));

import {
  RETIRED_UNIT_PATHS, VISUAL_CONVERSIONS, convertedValue, fillNewKeys, storePath,
} from '../convertVisual';
import { getSettingsByPaths, importSettings, invalidateSettingsCache } from '../endpoints';
import { getNestedValue, transformApiToClientSettings } from '../schemaMappings';
import { DEFAULT_GRAPH_TYPE_VISUALS } from '../defaults';
import type { AllSettings } from '../types';
import { ALL_FIELDS } from '../../../features/control-center/registry/settingsRegistry';
import { actingField } from '../../../features/control-center/registry/nodeSizePair';
import { labelMaxWidth } from '../../../features/graph/overview/labelRunner';
import { densityUserBlend } from '../../../features/graph/overview/edgeDensity';
import { cloudPlacement, cloudPointSize } from '../../../features/visualisation/memoryCloud/cloudFrame';
import { largestSetOf, nodeSizeOf, nodeSizesOf, nodeWorldScale } from '../../../features/graph/utils/nodeScaling';
import { hullOpacities } from '../../../features/graph/components/ClusterHulls';
import { spriteSizePx } from '../../../rendering/materials/OverviewNodeMaterial';
import { stripRemovedPaths } from '../../../store/settings/retiredPaths';

const conversion = (to: string) => VISUAL_CONVERSIONS.find((c) => c.to === to)!;
/** Old values at both ends, the default and one between, with the new value for each. */
const cases = (to: string): { old: number[]; now: number }[] =>
  (conversion(to).examples as [number[], number][]).map(([old, now]) => ({ old, now }));
const at = (doc: unknown, path: string) => getNestedValue(doc as Record<string, unknown>, path);

describe('the browser reads the conversion table as the server does', () => {
  it('gives every worked example of the table', () => {
    expect(VISUAL_CONVERSIONS.length).toBe(12);
    for (const c of VISUAL_CONVERSIONS) for (const { old, now } of cases(c.to)) {
      expect(convertedValue(c, old), `${c.to} of ${old}`).toBeCloseTo(now, 9);
    }
  });

  it('every new value has its default from the old defaults and fits its slider', () => {
    const defaults = transformApiToClientSettings({} as AllSettings);
    for (const c of VISUAL_CONVERSIONS) {
      expect(at(defaults, storePath(c.to)), c.to).toBeCloseTo(convertedValue(c, c.from.map((s) => s.was))!, 9);
      // The largest set's size is on the row of nodes.nodeSize while it acts.
      const field = [...ALL_FIELDS, ...ALL_FIELDS.map((f) => actingField(f, 'ontology'))].find((f) => f.path === storePath(c.to));
      // The tubes' emission never had a control.
      if (c.to === 'glow.edgeEmission') { expect(field).toBeUndefined(); continue; }
      const [lowest, highest] = [cases(c.to)[0].now, cases(c.to)[3].now];
      expect(field!.min!, c.to).toBeLessThanOrEqual(lowest);
      expect(field!.max!, c.to).toBeGreaterThanOrEqual(highest);
    }
  });
});

describe('what is drawn is the same before and after', () => {
  it('label width', () => {
    for (const { old: [v], now } of cases('labels.maxWidthEm')) {
      expect(labelMaxWidth(now, 0.7)).toBeCloseTo((v / 0.4) * 0.7, 6);
    }
  });

  it('overview line opacity, and how far it lifts the density rule', () => {
    const was = (v: number) => (v <= 0.15 ? (v / 0.15) * 0.6 : 0.6 + ((v - 0.15) / 0.15) * 0.4);
    const wasBlend = (scale: number, v: number) => (v > 0.15 ? scale + (1 - scale) * Math.min(1, (v - 0.15) / 0.15) : scale);
    for (const v of [0, 0.05, 0.1125, 0.15, 0.2, 0.3]) {
      const now = convertedValue(conversion('graphView.overviewEdges.opacity'), [v])!;
      expect(now).toBeCloseTo(was(v), 8);
      expect(densityUserBlend(0.2, now)).toBeCloseTo(wasBlend(0.2, v), 8);
    }
  });

  it('memory cloud: size, place and points', () => {
    const cloud = { centre: [5, -3, 2] as [number, number, number], radius: 80 };
    const graph = { centre: [90, -3, -14] as [number, number, number], radius: 300 };
    for (const { old: [v], now } of cases('embeddingCloud.radiusInGraphs')) {
      expect(cloudPlacement(cloud, graph, now).scale).toBeCloseTo(10 * (v / 5) * (300 / 80), 6);
      expect(cloudPlacement(cloud, null, now).scale).toBeCloseTo(10 * v, 6);
    }
    for (const { old: [v], now } of cases('embeddingCloud.pointSizeInCloud')) {
      for (const scale of [0.01, 5, 9.06]) expect(cloudPointSize(now, scale)).toBeCloseTo(Math.max(0.5, (v * scale) / 5), 6);
    }
  });

  it('knowledge nodes and their sprites; ontology and agents keep the shared size', () => {
    const node = { id: '1', label: 'n', metadata: { authority: 0.5 } } as never;
    const links = new Map([['1', 9]]);
    for (const { old: [size, times], now } of cases('graphTypeVisuals.knowledgeGraph.nodeSize')) {
      const visuals = { ...DEFAULT_GRAPH_TYPE_VISUALS, knowledgeGraph: { ...DEFAULT_GRAPH_TYPE_VISUALS.knowledgeGraph, nodeSize: now } } as never;
      const scale = (mode: 'knowledge_graph' | 'ontology' | 'agent') => nodeWorldScale(node, links, mode, undefined, visuals, { shared: size, largestSet: 9, largestMode: null });
      const was = (1 + 3 * 0.4) * (1 + 0.5 * 0.5) * times * size;
      expect(scale('knowledge_graph')).toBeCloseTo(was, 6);
      expect(spriteSizePx(scale('knowledge_graph'), now, 4)).toBeCloseTo(4 * (was / (size * 2.5)), 6);
      expect(scale('ontology')).toBeCloseTo((1 + 3 * 0.8) * size, 6);
      expect(scale('agent')).toBeCloseTo(size, 6);
    }
  });
});

describe('the largest set', () => {
  const node = { id: '1', label: 'n', metadata: { authority: 0.5, file_size: '4000' } } as never;
  const links = new Map([['1', 9]]);
  const scaleOf = (stored: { nodeSize?: number; largestSetSize?: number }, largest: 'knowledge_graph' | 'ontology' | 'agent' | null, knowledge = 1) =>
    (mode: 'knowledge_graph' | 'ontology' | 'agent') => nodeWorldScale(node, links, mode, undefined,
      { ...DEFAULT_GRAPH_TYPE_VISUALS, knowledgeGraph: { ...DEFAULT_GRAPH_TYPE_VISUALS.knowledgeGraph, nodeSize: knowledge } } as never, nodeSizesOf(stored, largest));

  it('its gems keep the size they had, whichever population it is', () => {
    for (const { old: [size, times], now } of cases('nodes.largestSetSize')) {
      const was = (1 + 3 * 0.4) * (1 + 0.5 * 0.5) * times * size;
      for (const mode of ['ontology', 'agent'] as const) {
        expect(scaleOf({ nodeSize: size, largestSetSize: now }, mode)(mode)).toBeCloseTo(was, 6);
      }
    }
  });

  it('is sized by its own value alone, and so are its dots', () => {
    for (const mode of ['ontology', 'agent'] as const) {
      const at = (largestSetSize: number, nodeSize = 0.4, knowledge = 1) => scaleOf({ nodeSize, largestSetSize }, mode, knowledge)(mode);
      expect(at(2)).toBeCloseTo(2 * at(1), 9);
      expect(at(1, 0.9, 2.5)).toBe(at(1));
      expect(nodeSizeOf(mode, DEFAULT_GRAPH_TYPE_VISUALS as never, nodeSizesOf({ largestSetSize: 1.75 }, mode))).toBe(1.75);
    }
    expect(nodeSizeOf('knowledge_graph', DEFAULT_GRAPH_TYPE_VISUALS as never, nodeSizesOf({ largestSetSize: 1.75 }, 'knowledge_graph'))).toBe(1);
  });

  it('is the largest population of 1000 or more, else knowledge when there is any', () => {
    const modes = (o: number, k: number, a = 0) => new Map([
      ...Array.from({ length: o }, (_, i) => [`o${i}`, 'ontology'] as const),
      ...Array.from({ length: k }, (_, i) => [`k${i}`, 'knowledge_graph'] as const),
      ...Array.from({ length: a }, (_, i) => [`a${i}`, 'agent'] as const),
    ]);
    expect(largestSetOf(modes(1500, 84))).toBe('ontology');
    expect(largestSetOf(modes(1000, 0))).toBe('ontology');
    expect(largestSetOf(modes(1500, 1600))).toBe('knowledge_graph');
    expect(largestSetOf(modes(999, 1))).toBe('knowledge_graph');
    expect(largestSetOf(modes(999, 0))).toBeNull();
    expect(largestSetOf(modes(10, 10, 1200))).toBe('agent');
  });

  it('does not move the smaller sets or knowledge', () => {
    const small = scaleOf({ nodeSize: 0.4, largestSetSize: 1 }, 'ontology');
    const grown = scaleOf({ nodeSize: 0.4, largestSetSize: 2 }, 'ontology');
    for (const mode of ['knowledge_graph', 'agent'] as const) expect(grown(mode)).toBe(small(mode));
  });
});

it('a hull outline is as strong as its own value says, whatever the fill', () => {
  expect(hullOpacities({ opacity: 0.02, outlineOpacity: 0.7 })).toEqual({ fill: 0.02, outline: 0.7 });
  expect(hullOpacities({ opacity: 0.5 })).toEqual({ fill: 0.5, outline: 0.8 });
});

describe('old copies and old writers', () => {
  const OLD = {
    nodes: { nodeSize: 0.8 }, edges: { opacity: 0.075 }, clusterHulls: { opacity: 0.02 },
    embeddingCloud: { cloudScale: 8, pointSize: 5, rotationSpeed: 0.001 }, animations: { waveSpeed: 2 },
  };
  const EXPECTED: [string, number][] = [
    ['visualisation.graphTypeVisuals.knowledgeGraph.nodeSize', 2],
    ['visualisation.graphs.knowledge.nodes.largestSetSize', 2],
    ['visualisation.graphView.overviewEdges.opacity', 0.3],
    ['visualisation.clusterHulls.outlineOpacity', 0.2],
    ['visualisation.embeddingCloud.radiusInGraphs', 16],
    ['visualisation.embeddingCloud.pointSizeInCloud', 1],
    ['visualisation.embeddingCloud.rotationRate', 0.06],
    ['visualisation.animations.waveRate', 6],
  ];
  beforeEach(() => { get.mockReset(); put.mockReset(); invalidateSettingsCache(); });

  it('a server document with only old keys loads as the same picture', async () => {
    get.mockResolvedValue({ data: { visual: OLD } });
    const all = await getSettingsByPaths(['visualisation']);
    for (const [path, value] of EXPECTED) expect(at(all, path), path).toBeCloseTo(value, 9);
    for (const path of RETIRED_UNIT_PATHS) expect(at(all, path), path).toBeUndefined();
    expect(at(all, 'visualisation.graphs.knowledge.nodes.nodeSize')).toBe(0.8);
    expect(at(all, 'visualisation.graphs.knowledge.edges.opacity')).toBe(0.075);
  });

  it('an export from before is converted on import and carries no old key on', () => {
    const file = JSON.stringify({ visualisation: { ...OLD, graphs: { knowledge: { nodes: OLD.nodes, edges: OLD.edges } }, nodes: undefined, edges: undefined } });
    const once = importSettings(file);
    for (const [path, value] of EXPECTED) expect(at(once, path), path).toBeCloseTo(value, 9);
    for (const path of RETIRED_UNIT_PATHS) expect(at(once, path), path).toBeUndefined();
    expect(importSettings(JSON.stringify(once))).toEqual(once);
  });

  it('an old key that comes back later does not move a new value', () => {
    const blob = stripRemovedPaths({ visualisation: { embeddingCloud: { cloudScale: 1, radiusInGraphs: 16 }, animations: { waveSpeed: 0.1, waveRate: 6 } } });
    expect(blob).toEqual({ visualisation: { embeddingCloud: { radiusInGraphs: 16 }, animations: { waveRate: 6 } } });
  });

  it('nothing stored, nothing filled; a value that is not a number counts as absent', () => {
    const empty = {};
    fillNewKeys(empty);
    expect(empty).toEqual({});
    const odd = { embeddingCloud: { cloudScale: 'big' } };
    fillNewKeys(odd);
    expect(odd).toEqual({ embeddingCloud: { cloudScale: 'big' } });
  });
});

it('the lights before the server\'s document arrives are the server\'s defaults', async () => {
  const { readFileSync } = (process as unknown as { getBuiltinModule(id: string): typeof import('fs') }).getBuiltinModule('fs');
  const { DEFAULT_LIGHTS } = await import('../defaults');
  const rust = readFileSync('../crates/visionclaw-domain/src/config/visualisation.rs', 'utf8');
  const of = (name: string) => Number(new RegExp(`${name}: ([\\d.]+),`).exec(rust)![1]);
  expect(DEFAULT_LIGHTS).toEqual({
    ambientLightIntensity: of('ambient_light_intensity'), directionalLightIntensity: of('directional_light_intensity'),
  });
});
