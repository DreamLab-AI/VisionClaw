/** "What does this rest on?" (ADR-2283): the calculation, and asking and answering in the node panel. */
import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import * as THREE from 'three';
import type { GraphData } from '../../managers/graphDataManager';
import { buildEdgesByNode, buildNodeById, type GraphIndex } from '../../utils/graphIndex';
import { HighlightMask } from '../../state/highlightMask';
import { ExploreStore } from '../../explore/exploreStore';
import { useGraphSelection } from '../../hooks/useGraphSelection';
import { NodeDetailPanel } from '../../components/NodeDetailPanel';
import { useSettingsStore } from '../../../../store/settingsStore';
import { footingOf } from '../footing';
import { answerFooting, checksText, forgetFooting, useFootingStore } from '../footingStore';

const NS = 'https://example.org/ns/v1#';
type Link = [from: string, to: string, relation?: string, provenance?: string];
/** Two pages like "a" (they share x and y with it) need "n"; "a" is recorded to need only "k". */
const LINKS: Link[] = [
  ['a', 'x'], ['a', 'y'], ['b', 'x'], ['b', 'y'], ['c', 'x'], ['c', 'y'],
  ['a', 'k', 'requires'], ['b', 'n', 'requires'], ['c', 'n', 'dependsOn'],
];
function graphOf(links: Link[], extra: string[] = [], number = (name: string) => name): GraphData {
  const names = [...new Set([...links.flatMap(([a, b]) => [a, b]), ...extra])];
  return {
    nodes: names.map((n) => ({ id: number(n), metadataId: `page-${n}`, label: `Page ${n}`, metadata: {} })),
    edges: links.map(([s, t, relation, provenance = 'asserted'], i) => ({
      id: `e${i}`, source: number(s), target: number(t), provenance,
      edgeType: relation ? 'dependency' : 'explicit_link', ...(relation && { owlPropertyIri: NS + relation }),
    })),
  } as unknown as GraphData;
}
const indexOf = (g: GraphData): GraphIndex => ({ nodeById: buildNodeById(g.nodes), edgesByNode: buildEdgesByNode(g.edges) });
const footing = (links: Link[], extra?: string[]) => footingOf(indexOf(graphOf(links, extra)), 'a')!;

describe('what a page rests on', () => {
  it('lists what is recorded, and suggests what similar pages need with those pages as the reason', () => {
    expect(footing(LINKS)).toEqual({ known: ['k'], suggested: [{ id: 'n', because: ['b', 'c'] }], told: 'yes' });
  });

  it('never suggests the page itself or a page already linked to it, either way', () => {
    expect(footing([...LINKS, ['b', 'a', 'requires']]).suggested.map((s) => s.id)).toEqual(['n']);
    expect(footing([...LINKS, ['a', 'n']]).suggested).toEqual([]);
    expect(footing([...LINKS, ['n', 'a']]).suggested).toEqual([]);
  });

  it('tells a need from "enables", which has the same edge type and points the other way', () => {
    const links = LINKS.map(([s, t, r, p]): Link => [s, t, r && 'enables', p]);
    expect(footing(links)).toMatchObject({ known: [], suggested: [] });
  });

  it.each(['derived', 'inferred'])('takes nothing from a link that is %s', (provenance) => {
    expect(footing(LINKS.map(([s, t, r]): Link => [s, t, r, r ? provenance : 'asserted']))).toMatchObject({ known: [], suggested: [] });
  });

  it('may still suggest a page that only a machine-made link joins: such a link does not say it is needed or known', () => {
    expect(footing([...LINKS, ['a', 'n', undefined, 'derived']]).suggested.map((x) => x.id)).toEqual(['n']);
  });

  it('names no page the graph held does not have', () => {
    const g = graphOf(LINKS);
    const without = { ...g, nodes: g.nodes.filter((n) => n.id !== 'n' && n.id !== 'k') };
    expect(footingOf(indexOf(without), 'a')).toMatchObject({ known: [], suggested: [] });
    expect(footingOf(indexOf(g), 'gone')).toBeNull();
  });

  it('puts the more alike page first, shows three at most, and does not depend on the order of the links', () => {
    // d shares one neighbour of the two; its needs come after those of b and c.
    const links: Link[] = [...LINKS, ['d', 'x'], ['d', 'q1', 'requires'], ['d', 'q2', 'requires'], ['d', 'q3', 'requires'], ['d', 'q4', 'requires']];
    const { suggested } = footing(links);
    expect(suggested.map((s) => s.id)).toEqual(['n', 'q1', 'q2']);
    expect(footing([...links].reverse()).suggested).toEqual(suggested);
  });

  it('counts a need two pages have before one that a single equal page has', () => {
    expect(footing([...LINKS, ['b', 'm', 'requires']]).suggested.map((s) => s.id)).toEqual(['n', 'm']);
  });

  it('takes what a neighbour needs, though no page is like this one', () => {
    expect(footing([['a', 'x'], ['x', 'm', 'requires']])).toEqual({ known: [], suggested: [{ id: 'm', because: ['x'] }], told: 'yes' });
  });

  it('says that it cannot tell when no link names its relation, and only partly when some of the page do not', () => {
    const bare = graphOf(LINKS);
    for (const e of bare.edges as Array<{ owlPropertyIri?: string }>) delete e.owlPropertyIri;
    expect(footingOf(indexOf(bare), 'a')).toEqual({ known: [], suggested: [], told: 'no' });
    const mixed = graphOf(LINKS);
    delete (mixed.edges.find((e) => e.source === 'a' && e.target === 'k') as { owlPropertyIri?: string }).owlPropertyIri;
    expect(footingOf(indexOf(mixed), 'a')).toMatchObject({ known: [], told: 'partly' });
    expect(footingOf(indexOf(mixed), 'b')).toMatchObject({ told: 'yes' });
  });

  it('is not put in doubt by a second copy of a link that says less, nor by a graph of plain links', () => {
    const g = graphOf(LINKS);
    const copy = { id: 'a-k-dependency', source: 'a', target: 'k', edgeType: 'dependency' };
    expect(footingOf(indexOf({ ...g, edges: [copy, ...g.edges] } as GraphData), 'a')).toMatchObject({ known: ['k'], told: 'yes' });
    expect(footing([['a', 'x'], ['a', 'y']])).toEqual({ known: [], suggested: [], told: 'yes' });
  });

  it('has nothing to say about a page nothing is linked to', () => {
    expect(footingOf(indexOf(graphOf(LINKS, ['alone'])), 'alone')).toMatchObject({ known: [], suggested: [] });
  });
});

let select: (id: string | null) => void;
const camera = new THREE.PerspectiveCamera();
const positions = { current: null };
const noCounts = new Map<string, number>();
const noIndex = new Map<string, number>();
let mask: HighlightMask;
let explore: ExploreStore;
const Harness: React.FC<{ data: GraphData }> = ({ data }) => {
  select = useGraphSelection({ graphData: data, nodeIdToIndexMap: noIndex, nodePositionsRef: positions, connectionCountMap: noCounts, camera, mask, explore }).setSelectedNodeId;
  return <NodeDetailPanel embedded />;
};
const ASK = 'What does this rest on?';
const switchTo = (showFooting: boolean | undefined) => useSettingsStore.setState({ settings: { provenance: { showFooting } } as never });
const pick = (id: string) => act(() => select(id));
const ask = () => fireEvent.click(screen.getByRole('button', { name: ASK }));
const answers = (of = 'Page n') => within(screen.getByRole('group', { name: `Your answer about ${of}` }));

describe('asking in the node panel', () => {
  const fetchSpy = vi.fn(async () => new Response('{}', { status: 404 }));
  const before = useSettingsStore.getState().settings;
  beforeEach(() => {
    vi.stubGlobal('fetch', fetchSpy);
    forgetFooting();
    mask = new HighlightMask(() => noIndex);
    explore = new ExploreStore(mask);
    switchTo(true);
  });
  afterEach(() => { cleanup(); vi.unstubAllGlobals(); useSettingsStore.setState({ settings: before }); });

  it.each([undefined, false])('is not offered while the switch is %s', (value) => {
    switchTo(value);
    render(<Harness data={graphOf(LINKS)} />);
    pick('a');
    expect(screen.getByTestId('node-detail-panel')).toHaveTextContent('Page a');
    expect(screen.queryByRole('button', { name: ASK })).toBeNull();
  });

  it('says nothing until asked, then shows both lists and the reason', () => {
    render(<Harness data={graphOf(LINKS)} />);
    pick('a');
    expect(screen.queryByText('May also need')).toBeNull();
    expect(useFootingStore.getState().footing).toBeNull();
    ask();
    expect(within(screen.getByRole('list', { name: 'Recorded as needed' })).getAllByRole('button').map((b) => b.textContent)).toEqual(['Page k']);
    expect(screen.getByRole('list', { name: 'May also need' })).toHaveTextContent('Page nNeeded by Page b, Page c');
    // Another page was not asked about.
    pick('b');
    expect(screen.queryByText('May also need')).toBeNull();
    pick('a');
    expect(screen.queryByText('May also need')).toBeNull();
  });

  it('keeps the answers, takes one back, copies them, and sends and stores nothing', async () => {
    const writeText = vi.fn(async (_: string) => undefined);
    vi.stubGlobal('navigator', Object.assign(Object.create(navigator), { clipboard: { writeText } }));
    render(<Harness data={graphOf(LINKS)} />);
    pick('a');
    ask();
    const calls = fetchSpy.mock.calls.length;
    const store = vi.spyOn(Storage.prototype, 'setItem');
    fireEvent.change(screen.getByRole('textbox', { name: /relying on this page/ }), { target: { value: 'choosing a database' } });
    fireEvent.click(answers().getByRole('button', { name: 'Not needed here' }));
    fireEvent.click(answers().getByRole('button', { name: 'Matters' }));
    expect(answers().getAllByRole('button', { pressed: true }).map((b) => b.textContent)).toEqual(['Matters']);
    await act(async () => { fireEvent.click(screen.getByRole('button', { name: 'Copy my checks' })); });
    expect(writeText).toHaveBeenCalledWith('Page a, relied on for: choosing a database\n- check Page n\n1 page: matters 1, already handled 0, not needed here 0, cannot tell 0');
    fireEvent.click(answers().getByRole('button', { name: 'Matters' }));
    expect(answers().queryAllByRole('button', { pressed: true })).toEqual([]);
    expect(fetchSpy.mock.calls.length).toBe(calls);
    expect(store).not.toHaveBeenCalled();
    store.mockRestore();
  });

  it('closes when the page gets another number, and keeps the answers under the page', () => {
    const { rerender } = render(<Harness data={graphOf(LINKS)} />);
    pick('a');
    ask();
    fireEvent.click(answers().getByRole('button', { name: 'Matters' }));
    rerender(<Harness data={graphOf(LINKS, [], (name) => `new-${name}`)} />);
    expect(screen.queryByText('May also need')).toBeNull();
    ask();
    expect(answers().getAllByRole('button', { pressed: true }).map((b) => b.textContent)).toEqual(['Matters']);
  });

  it('does not say that a page needs nothing in a graph that came over the socket', async () => {
    const { graphDataManager } = await import('../../managers/graphDataManager');
    const { handleTextMessage } = await import('../../../../store/websocket/textMessageHandler');
    const offered = vi.spyOn(graphDataManager, 'offerServerGraphLoad').mockResolvedValue(undefined as never);
    const number = (n: string) => String([...'axybckn'].indexOf(n) + 1);
    const g = graphOf(LINKS, [], number);
    await handleTextMessage({
      type: 'initialGraphLoad', timestamp: 1,
      nodes: g.nodes.map((n) => ({ id: Number(n.id), metadata_id: `page-${n.label}`, label: n.label, x: 0, y: 0, z: 0, vx: 0, vy: 0, vz: 0 })),
      edges: g.edges.map((e) => ({ id: e.id, source_id: Number(e.source), target_id: Number(e.target), weight: 1, edge_type: e.edgeType })),
    } as never, (() => ({ emit: () => undefined })) as never, (() => undefined) as never);
    expect(offered).toHaveBeenCalled();
    const arrived = offered.mock.calls[0].find((x) => (x as GraphData | undefined)?.edges) as GraphData;
    offered.mockRestore();
    expect(arrived.edges).toHaveLength(LINKS.length);
    render(<Harness data={arrived} />);
    pick('1');
    ask();
    expect(screen.getByRole('region', { name: 'What this rests on' })).toHaveTextContent('Cannot say');
    expect(screen.queryByText('None in the graph held here.')).toBeNull();
    // Answers given before stay within reach, and the advice to reload says what it costs.
    act(() => answerFooting({ page: 'page-z', label: 'Page z' }, { page: 'page-n', label: 'Page n' }, 'matters'));
    expect(screen.getByRole('button', { name: 'Copy my checks' })).toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'What this rests on' })).toHaveTextContent('copy them first');
  });

  it('is closed by switching it off, and stays closed when it is switched on again', () => {
    render(<Harness data={graphOf(LINKS)} />);
    pick('a');
    ask();
    act(() => switchTo(false));
    act(() => switchTo(true));
    expect(screen.getByRole('button', { name: ASK })).toHaveAttribute('aria-expanded', 'false');
    expect(useFootingStore.getState().footing).toBeNull();
  });

  it('never files answers under a number: a page without an identity goes by its name', () => {
    const g = graphOf(LINKS);
    for (const n of g.nodes as Array<{ metadataId?: string }>) delete n.metadataId;
    render(<Harness data={g} />);
    pick('a');
    ask();
    fireEvent.click(answers().getByRole('button', { name: 'Matters' }));
    expect(Object.keys(useFootingStore.getState().asked)).toEqual(['name:Page a']);
  });

  it('counts pages with an answer only', () => {
    expect(checksText({ p: { label: 'P', reliance: 'x', answers: {} } })).toMatch(/^0 pages: matters 0/);
  });
});
