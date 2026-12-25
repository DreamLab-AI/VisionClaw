import { describe, it, expect } from 'vitest';
import { edgeOpacityFromCommand } from '../../../visualisation/components/CommandInput';
import { serverBucketForPath } from '../../../../api/settings/schemaMappings';
import { getSectionPaths } from '../../../../store/settings/settingsHelpers';
import { DEFAULT_EDGES_SETTINGS, DEFAULT_GRAPH_VIEW } from '../../../../api/settings/defaults';
import { ALL_FIELDS } from '../../../control-center/registry/settingsRegistry';

it('the chat\'s percentages end where the tubes\' slider ends', () => {
  const tubes = ALL_FIELDS.find((f) => f.path === 'visualisation.graphs.knowledge.edges.opacity')!;
  expect(edgeOpacityFromCommand('edge opacity 100%')!.tubes).toBe(tubes.max);
});

describe('edgeOpacityFromCommand: chat edge requests target edges', () => {
  it('ignores commands that are not about edges', () => {
    expect(edgeOpacityFromCommand('make nodes transparent')).toBeNull();
    expect(edgeOpacityFromCommand('make edges thicker')).toBeNull();
  });
  it('reads transparency as the inverse of opacity, on each slider', () => {
    expect(edgeOpacityFromCommand('set edge transparency to 70%')).toEqual({ lines: 0.3, tubes: 0.09 });
    expect(edgeOpacityFromCommand('edge opacity 50%')).toEqual({ lines: 0.5, tubes: 0.15 });
    expect(edgeOpacityFromCommand('edge opacity 100%')).toEqual({ lines: 1, tubes: 0.3 });
    expect(edgeOpacityFromCommand('make the edges 100% transparent')).toEqual({ lines: 0, tubes: 0 });
  });
  it('handles relative wording without a number', () => {
    expect(edgeOpacityFromCommand('make the links fainter')).toEqual({ lines: DEFAULT_GRAPH_VIEW.overviewEdges.opacity * 0.5, tubes: DEFAULT_EDGES_SETTINGS.opacity * 0.5 });
    expect(edgeOpacityFromCommand('make edges more opaque')).toEqual({ lines: 0.96, tubes: 0.24 });
  });
});

describe('getSectionPaths("visual"): a visual broadcast re-reads edge opacity', () => {
  it('covers the edges section and never physics or the server rendering document', () => {
    const paths = getSectionPaths('visual');
    expect(paths).toContain('visualisation.graphs.knowledge.edges');
    // only the rendering keys the visual bucket holds (agent colours, budgets), never the
    // RenderingSettings fields /api/settings/rendering owns
    expect(paths.filter((p) => p.startsWith('visualisation.rendering')).every((p) => serverBucketForPath(p) === 'visual')).toBe(true);
    expect(paths).not.toContain('visualisation.rendering.ambientLightIntensity');
    expect(paths.some((p) => p.includes('.physics'))).toBe(false);
  });
});
