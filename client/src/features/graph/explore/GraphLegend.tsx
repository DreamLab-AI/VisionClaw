/**
 * <GraphLegend/> — the legend for the active colour and size encodings (ADR-2184 D4).
 *
 * Mounting it also installs the column encoder (`useExploreEncoding`) and keeps
 * the node table fed, so colour-by / size-by take effect wherever the legend is
 * mounted, even with `explore.showLegend` off (it then renders nothing). The
 * menus lane positions it through `className` / `style`.
 *
 * Categorical: one swatch per value with its node count, "other" and "no value"
 * rows. Hover or focus highlights a row's nodes; a click greys out the rest
 * (`filter:explore:legend`, so "Clear filters" clears it) and a second click
 * brings them back. Shift-click adds a row. Long lists fold, keeping the colours in view. Communities show the server's names
 * and the detection run behind them. Relations: the edge types on the graph, each
 * a button that dims its edges (state/relationVisibility.ts). Numeric / temporal: the sequential ramp with min and max. Size: a
 * small-to-large dot pair with min and max.
 */
import React, { useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { useSettingsStore } from '../../../store/settingsStore';
import { GlassPanel } from '../../control-center/primitives/GlassPanel';
import { useExploreEncoding, useExploreState, useExploreTableSource } from './useExplore';
import { writeEmphasis } from './filterRegistry';
import { HIGHLIGHT_SEARCH_HIT } from '../state/highlightMask';
import {
  domainMixLine, partitionSignature, planCommunityLayers, provenanceLine, type CommunityLabelsResponse, type LocalCommunities,
} from '../utils/communityLabels';
import { useCommunityLabels } from '../utils/useCommunityLabels';
import { rampCss } from '../state/analyticColours';
import type { NodeColumns } from './tableSchema';
import { followGroups } from './followGroups';
import { getEdgeTypeColor } from '../hooks/useGraphNodeColors';
import { usePathStore } from '../paths/pathStore';
import { relationVisibility, UNTYPED, type RelationCount } from '../state/relationVisibility';
import { NULL_COLOR, OTHER_COLOR, type LegendEntry, type LegendModel } from './columnEncoder';

const nf = new Intl.NumberFormat('en-GB', { maximumFractionDigits: 2 });
const df = new Intl.DateTimeFormat('en-GB', { year: 'numeric', month: 'short', day: 'numeric' });

export function formatValue(v: number, temporal: boolean): string {
  if (!Number.isFinite(v)) return '—';
  return temporal ? df.format(new Date(v)) : nf.format(v);
}

/** Human column name: `quality_score` → "Quality score". */
export function columnLabel(name: string): string {
  const s = name.replace(/_/g, ' ');
  return s.charAt(0).toUpperCase() + s.slice(1);
}

const css = {
  panel: { padding: '10px 12px', minWidth: 180, maxWidth: 260, fontSize: 12, lineHeight: 1.35 } as React.CSSProperties,
  title: { fontWeight: 600, marginBottom: 4 } as React.CSSProperties,
  list: { listStyle: 'none', margin: 0, padding: 0 } as React.CSSProperties,
  row: { display: 'flex', alignItems: 'center', gap: 6, padding: '1px 0' } as React.CSSProperties,
  swatch: (color: string): React.CSSProperties => ({
    width: 10, height: 10, borderRadius: '50%', background: color, flex: '0 0 auto',
    boxShadow: '0 0 0 1px rgba(255,255,255,0.25)',
  }),
  button: (pressed: boolean): React.CSSProperties => ({
    display: 'flex', alignItems: 'center', gap: 6, width: '100%', padding: '1px 4px', margin: '0 -4px',
    boxSizing: 'content-box', border: 0, borderRadius: 4, font: 'inherit', color: 'inherit', textAlign: 'left',
    cursor: 'pointer', background: pressed ? 'rgba(255,255,255,0.16)' : 'transparent',
  }),
  line: (color: string): React.CSSProperties => ({ width: 14, height: 3, borderRadius: 2, background: color, flex: '0 0 auto' }),
  value: { flex: 1, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' } as React.CSSProperties,
  count: { opacity: 0.7, fontVariantNumeric: 'tabular-nums' } as React.CSSProperties,
  ramp: { height: 8, borderRadius: 4, background: rampCss(), margin: '4px 0 2px' } as React.CSSProperties,
  ends: { display: 'flex', justifyContent: 'space-between', opacity: 0.8, fontVariantNumeric: 'tabular-nums' } as React.CSSProperties,
  strip: { display: 'flex', flexWrap: 'wrap', gap: 3, flex: 1 } as React.CSSProperties,
  section: { marginTop: 5 } as React.CSSProperties,
};

/** What a row does; omitted, the rows are plain text. */
export interface LegendActions {
  /** Values isolated in `column`, empty when none. */
  picked(column: string): readonly string[];
  pick(column: string, values: readonly string[], add: boolean): void;
  /** Highlight the nodes holding one of `values`, or stop with `null`. */
  preview(column: string, values: readonly string[] | null): void;
}

const Row: React.FC<{
  color: string; label: string; detail?: string; count: number;
  column: string; values?: readonly string[]; actions?: LegendActions;
}> = ({ color, label, detail, count, column, values, actions }) => {
  const body = (
    <>
      <span style={css.swatch(color)} aria-hidden="true" />
      <span style={css.value}>{label}</span>
      <span style={css.count}>{nf.format(count)}</span>
    </>
  );
  const title = detail ? `${label}:${detail.startsWith('\n') ? '' : ' '}${detail}` : undefined;
  if (!actions || !values?.length) return <li style={css.row} title={title}>{body}</li>;
  const picked = new Set(actions.picked(column));
  const pressed = values.every((v) => picked.has(v));
  return (
    <li title={title}>
      <button type="button" aria-pressed={pressed} aria-label={`${label}, ${nf.format(count)} nodes`} style={css.button(pressed)}
        onClick={(e) => actions.pick(column, values, e.shiftKey)}
        onMouseEnter={() => actions.preview(column, values)} onMouseLeave={() => actions.preview(column, null)}
        onFocus={() => actions.preview(column, values)} onBlur={() => actions.preview(column, null)}>
        {body}
      </button>
    </li>
  );
};

/** Rows a legend list shows before it folds. */
const FOLD_COLOURS = 5;
const FOLD_RELATIONS = 3;

/**
 * The first `limit` rows, and the rest folded into one button that still shows
 * their colours and names them on hover. A row in use (`pinned`) never folds:
 * it is what the user clicks to undo.
 */
const FoldedList: React.FC<{
  items: readonly { key: string; color: string; label: string; pinned: boolean; row: React.ReactNode }[];
  limit: number; children?: React.ReactNode;
}> = ({ items, limit, children }) => {
  const [open, setOpen] = useState(false);
  // One hidden row would save nothing: the button takes its place.
  const folds = items.length > limit + 1;
  const hidden = folds ? items.filter((x, i) => i >= limit && !x.pinned) : [];
  const shown = open ? items : items.filter((x) => !hidden.includes(x));
  return (
    <ul style={css.list}>
      {shown.map((x) => x.row)}
      {hidden.length > 0 && (
        <li>
          <button type="button" aria-expanded={open} style={css.button(false)} onClick={() => setOpen(!open)}
            title={open ? undefined : hidden.map((x) => x.label).join('\n')}>
            <span style={{ opacity: 0.85, whiteSpace: 'nowrap' }}>{open ? 'Show fewer' : `${hidden.length} more`}</span>
            {!open && (
              <span aria-hidden="true" style={css.strip}>
                {hidden.map((x) => <span key={x.key} style={{ ...css.swatch(x.color), width: 7, height: 7 }} />)}
              </span>
            )}
          </button>
        </li>
      )}
      {children}
    </ul>
  );
};

const Section: React.FC<{ entry: LegendEntry; actions?: LegendActions }> = ({ entry, actions }) => {
  const name = columnLabel(entry.column);
  const title = entry.title ?? `${entry.channel === 'color' ? 'Colour' : 'Size'}: ${name}`;
  const titleId = `graph-legend-${entry.channel}-${entry.column}`;
  if (entry.kind === 'categorical') {
    const rowActions = entry.selectable === false ? undefined : actions;
    return (
      <section style={css.section} aria-labelledby={titleId} data-testid={`legend-${entry.channel}`}>
        <div id={titleId} style={css.title}>{title}</div>
        <FoldedList limit={FOLD_COLOURS} items={entry.swatches.map((s) => ({
          key: s.value, color: s.color, label: s.label ?? s.value,
          pinned: rowActions?.picked(entry.column).includes(s.value) ?? false,
          row: (
            <Row key={s.value} color={s.color} label={s.label ?? s.value} detail={s.detail} count={s.count}
              column={entry.column} values={[s.value]} actions={rowActions} />
          ),
        }))}>
          {entry.other > 0 && (
            <Row color={entry.otherColor ?? OTHER_COLOR} label="Other" detail={entry.otherDetail} count={entry.other}
              column={entry.column} values={entry.otherValues} actions={rowActions} />
          )}
          {entry.nulls > 0 && (
            <Row color={entry.nullColor ?? NULL_COLOR} label={entry.nullLabel ?? 'No value'} count={entry.nulls} column={entry.column} />
          )}
        </FoldedList>
        {entry.note && <div style={{ ...css.count, ...css.value }} title={entry.note}>{entry.note}</div>}
      </section>
    );
  }
  const min = formatValue(entry.min, entry.temporal);
  const max = formatValue(entry.max, entry.temporal);
  const noData = !Number.isFinite(entry.min);
  return (
    <section style={css.section} aria-labelledby={titleId} data-testid={`legend-${entry.channel}`}>
      <div id={titleId} style={css.title}>{title}{noData && <span style={{ ...css.count, fontWeight: 400 }}> (no values)</span>}</div>
      {noData ? null : entry.channel === 'color' ? (
        <div role="img" aria-label={`${name} from ${min} to ${max}`}>
          <div style={css.ramp} />
          <div style={css.ends}><span>{min}</span><span>{max}</span></div>
        </div>
      ) : (
        <div role="img" aria-label={`${name}: small ${min}, large ${max}`} style={{ ...css.ends, alignItems: 'center' }}>
          <span style={css.row}><span style={{ ...css.swatch('#cfd8dc'), width: 5, height: 5 }} />{min}</span>
          <span style={css.row}>{max}<span style={{ ...css.swatch('#cfd8dc'), width: 14, height: 14 }} /></span>
        </div>
      )}
      {entry.nulls > 0 && !noData && <div style={css.count}>{nf.format(entry.nulls)} without a value</div>}
      {entry.note && <div style={css.count}>{entry.note}</div>}
    </section>
  );
};

/** The relation types on the graph; a click dims a type's edges and nothing else. */
const Relations: React.FC<{ relations: readonly RelationCount[] }> = ({ relations }) => (
  <section style={css.section} aria-labelledby="graph-legend-relations" data-testid="legend-relations">
    <div id="graph-legend-relations" style={css.title}>Relations</div>
    <FoldedList limit={FOLD_RELATIONS} items={relations.map(({ type, count }) => {
      const dimmed = relationVisibility.isDimmed(type);
      const color = `#${getEdgeTypeColor(type === UNTYPED ? undefined : type).getHexString()}`;
      return {
        key: type, color, label: columnLabel(type), pinned: dimmed,
        row: (
          <li key={type}>
            <button type="button" aria-pressed={!dimmed} aria-label={`${columnLabel(type)}, ${nf.format(count)} links`} title={dimmed ? 'Show these edges' : 'Dim these edges'}
              style={{ ...css.button(false), opacity: dimmed ? 0.45 : 1 }} onClick={() => relationVisibility.toggle(type)}>
              <span style={css.line(color)} aria-hidden="true" />
              <span style={css.value}>{columnLabel(type)}</span>
              <span style={css.count}>{nf.format(count)}</span>
            </button>
          </li>
        ),
      };
    })} />
  </section>
);

/** Presentational legend for a model (exported for tests and custom hosts). */
export const LegendView: React.FC<{ legend: LegendModel; actions?: LegendActions; relations?: readonly RelationCount[] } & React.HTMLAttributes<HTMLDivElement>> = ({ legend, actions, relations = [], style, ...rest }) => {
  if (legend.entries.length === 0 && relations.length === 0) return null;
  return (
    <GlassPanel elevation="overlay" role="group" aria-label="Graph legend" data-testid="graph-legend"
      data-scene-occluder="" style={{ ...css.panel, ...style }} {...rest}>
      {legend.entries.map((e) => <Section key={`${e.channel}:${e.column}`} entry={e} actions={actions} />)}
      {relations.length > 0 && <Relations relations={relations} />}
    </GlassPanel>
  );
};

/**
 * The live legend. Under colorBy 'scheme' it describes today's look for the
 * active `nodes.colorScheme` (domain, type, community, cluster, centrality).
 * Renders nothing when `explore.showLegend` is off, or when there are no edges,
 * the scheme has no legend (base, sssp, cycles) and sizeBy is 'none'.
 */
export const GraphLegend: React.FC<React.HTMLAttributes<HTMLDivElement>> = (props) => {
  useExploreTableSource();
  const legend = useExploreEncoding();
  const showLegend = useSettingsStore((s) => s.settings?.visualisation?.graphView?.explore?.showLegend ?? true);
  const signature = useMemo(() => communitySignature(legend), [legend]);
  const labels = useCommunityLabels(showLegend && signature !== '', signature);
  const { table } = useExploreState();
  const local = useMemo(() => localCommunities(table), [table]);
  const named = useMemo(() => withCommunityNames(legend, labels, local), [legend, labels, local]);
  const actions = useLegendActions(legend, showLegend);
  // The node panel explains distance colours; the scheme's own colours are not on screen.
  const byDistance = usePathStore((s) => s.distances !== null);
  const shown = useMemo(() => (byDistance ? { ...named, entries: named.entries.filter((e) => e.channel !== 'color') } : named), [named, byDistance]);
  const relations = useSyncExternalStore(relationVisibility.subscribe, () => relationVisibility.present);
  useSyncExternalStore(relationVisibility.subscribe, () => relationVisibility.version);
  // A dimmed relation is brought back by its row, so without rows none stays dimmed.
  useEffect(() => {
    if (!showLegend) return;
    return () => { relationVisibility.restoreAll(); };
  }, [showLegend]);
  if (!showLegend) return null;
  return <LegendView legend={shown} actions={actions} relations={relations} {...props} />;
};

/** The community rows as a partition signature; '' when communities are not in the legend. */
function communitySignature(legend: LegendModel): string {
  const e = legend.entries.find((x) => x.kind === 'categorical' && x.column === 'community');
  if (e?.kind !== 'categorical') return '';
  return partitionSignature(new Map([...e.swatches.map((s): [number, number] => [Number(s.value), s.count]), [0, e.other]]));
}

/** The communities the table holds, to tell which labels describe them. */
function localCommunities(table: NodeColumns | null): LocalCommunities {
  const byNode = new Map<number, number>();
  const counts = new Map<number, number>();
  const id = table?.columns.id;
  const c = table?.columns.community;
  if (table && id?.type === 'text' && c?.type === 'categorical') {
    for (let i = 0; i < table.rowCount; i++) {
      if (!table.present[i]) continue;
      const community = c.codes[i] < 0 ? 0 : Number(c.dictionary[c.codes[i]]);
      byNode.set(Number(id.values[i]), community);
      if (community > 0) counts.set(community, (counts.get(community) ?? 0) + 1);
    }
  }
  return { communityOf: (node) => byNode.get(node), counts };
}

/**
 * Put the server's names, and the run they come from, on the community rows. Only
 * labels that fit the communities held here count (the ADR-2206 freshness rule):
 * after a new run the old names would sit on groups that took over their ids.
 */
export function withCommunityNames(legend: LegendModel, labels: CommunityLabelsResponse | null, local: LocalCommunities): LegendModel {
  const { hulls, chips, stale } = planCommunityLayers(labels, local);
  const fresh = [...hulls, ...chips].filter((c) => c.label);
  const byId = new Map(fresh.map((c) => [String(c.communityId), c]));
  const run = stale > 0 && hulls.length + chips.length === 0 ? null : labels?.lastRun;
  return {
    entries: legend.entries.map((e) => {
      if (e.kind !== 'categorical' || e.column !== 'community') return e;
      return {
        ...e,
        note: provenanceLine(run) ?? e.note,
        // these communities have a name in the scene but no row of their own
        otherDetail: (e.otherValues ?? []).flatMap((v) => {
          const c = byId.get(v);
          const mix = c && domainMixLine(c);
          return c ? [`\n${c.label}${mix ? `: ${mix}` : ''}`] : [];
        }).join('') || undefined,
        swatches: e.swatches.map((s) => {
          const c = byId.get(s.value);
          if (!c) return { ...s, label: `Community ${s.value}` };
          return { ...s, label: c.label, detail: domainMixLine(c) || undefined };
        }),
      };
    }),
  };
}

/** The legend's own crossfilter widget and emphasis source. */
export const LEGEND_WIDGET = 'legend';
const LEGEND_PREVIEW = 'emph:legend';

/** Ids of the rows whose categorical `column` holds one of `values`. */
function idsHolding(table: NodeColumns | null, column: string, values: readonly string[]): string[] {
  const c = table?.columns[column];
  const id = table?.columns.id;
  if (!table || id?.type !== 'text' || !c) return [];
  const wanted = new Set(values);
  const out: string[] = [];
  for (let i = 0; i < table.rowCount; i++) {
    const v = c.type === 'categorical' ? c.dictionary[c.codes[i]] : c.type === 'boolean' && c.values[i] >= 0 ? String(c.values[i] === 1) : undefined;
    if (table.present[i] && v !== undefined && wanted.has(v)) out.push(id.values[i]!);
  }
  return out;
}

function useLegendActions(legend: LegendModel, shown: boolean): LegendActions {
  const { store, table, version } = useExploreState();
  const clause = store.getClause(LEGEND_WIDGET);
  const pickedColumn = clause?.kind === 'values' ? clause.column : null;

  // A new run renumbers the communities: the pick moves to the ids its nodes have now. Before paint,
  // because the table has already put the old ids on the graph. A pick that no row stands for (the
  // group is gone, the colouring changed, the legend was hidden) would grey out the whole graph with
  // nothing to click off, so it is released.
  const lastTable = useRef<NodeColumns | null>(null);
  useLayoutEffect(() => {
    const before = lastTable.current;
    if (table) lastTable.current = table;
    if (clause?.kind !== 'values' || !table) return;
    const now = before && before !== table ? followGroups(before, table, clause.column, clause.values) : clause.values;
    const e = !shown ? undefined : legend.entries.find((x) => x.kind === 'categorical' && x.column === clause.column);
    const values = e?.kind === 'categorical' ? new Set([...e.swatches.map((s) => s.value), ...(e.otherValues ?? [])]) : null;
    if (!values || !now.some((v) => values.has(v))) store.setClause(LEGEND_WIDGET, null);
    else if (now !== clause.values) store.setClause(LEGEND_WIDGET, { ...clause, values: now });
  }, [legend, shown, table, clause, store]);
  useEffect(() => () => {
    writeEmphasis(LEGEND_PREVIEW, HIGHLIGHT_SEARCH_HIT, null);
    // Without the legend there is no row left to release the pick.
    if (store.getClause(LEGEND_WIDGET)) store.setClause(LEGEND_WIDGET, null);
  }, [store]);

  return useMemo<LegendActions>(() => ({
    picked: (column) => (clause?.kind === 'values' && column === pickedColumn ? clause.values : []),
    pick: (column, values, add) => {
      const now = clause?.kind === 'values' && pickedColumn === column ? clause.values : [];
      const on = values.every((v) => now.includes(v)) && now.length > 0;
      const rest = now.filter((v) => !values.includes(v));
      const next = add ? (on ? rest : [...rest, ...values]) : on && rest.length === 0 ? [] : [...values];
      store.setClause(LEGEND_WIDGET, next.length ? { kind: 'values', column, values: next } : null);
    },
    preview: (column, values) => {
      writeEmphasis(LEGEND_PREVIEW, HIGHLIGHT_SEARCH_HIT, values && idsHolding(table, column, values));
    },
    // `version` covers a clause changed elsewhere ("Clear filters")
  }), [store, table, clause, pickedColumn, version]); // eslint-disable-line react-hooks/exhaustive-deps
}

export default GraphLegend;
