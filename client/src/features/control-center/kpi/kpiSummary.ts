// REC-4 / ADR-043 resurrection (PRD-023 WP-8): pure logic for the control-centre
// four-KPI dashboard panel.
//
// Renderer-free and DOM-free so the envelope unwrapping and the tile
// normalisation are unit-testable without a live fetch. The stateful consumer
// that fetches `/api/kpi/summary` is `useKpiSummary`; the panel is `KpiPanel`.
//
// The honesty rule this module enforces (WP-8 falsification): a KPI with no
// source event yet renders as "awaiting data source" with its source NAMED and
// NO numeric value. A computed KPI carries the value it was evidenced with.

export type KpiStatus = 'computed' | 'awaiting_data_source' | 'no_decided_cases';

/**
 * Decisions behind a decision-derived KPI, by who signed them
 * (`services/kpi_compute.rs::SignerCounts`). Owner rulings 2026-12-20: a
 * custodial approval (a key an agent holds on the owner's behalf) and an
 * agent-only approval are counted apart and never as a human's.
 */
export interface RawSignerCounts {
  human: number;
  custodial: number;
  no_human_signer: number;
  unlabelled: number;
  system: number;
  /**
   * Writes through `POST /api/ingest/writeback`: an unsigned administrative
   * write, never a human review. Older servers omit it.
   */
  unsigned_administrative?: number;
}

/** One tile as the server emits it (`services/kpi_compute.rs::KpiTile`). */
export interface RawKpiTile {
  kpi: string;
  label: string;
  status: KpiStatus | string;
  value?: number;
  confidence?: number;
  unit?: string;
  numerator?: number;
  denominator?: number;
  sample_count?: number;
  snapshot_id?: number;
  window_days?: number;
  source: string;
  signers?: RawSignerCounts;
}

/** The `/api/kpi/summary` payload (`services/kpi_compute.rs::KpiSummary`). */
export interface RawKpiSummary {
  tiles?: RawKpiTile[];
  computed_at_ms?: number;
  window_days?: number;
  sha?: string;
}

/** A tile normalised for rendering. */
export interface KpiTileView {
  kpi: string;
  label: string;
  computed: boolean;
  /** Present only for a computed KPI — never fabricated for an awaiting one. */
  valueText?: string;
  /** Confidence as a whole percentage (0–100), computed KPIs only. */
  confidencePct?: number;
  /** A short derivation detail (e.g. numerator ÷ denominator). */
  detail?: string;
  sampleCount?: number;
  snapshotId?: number;
  /** The named source stream — always present (documents or names-what's-missing). */
  source: string;
  /** The honest label for an awaiting KPI. Absent for a computed one. */
  awaitingText?: string;
  /**
   * Who signed the decisions behind this KPI, e.g. "signed: 3 human · 1
   * custodial · 1 no human signer". Present whenever the server sent a split,
   * computed or not, so a window with only custodial decisions says so.
   */
  signersText?: string;
}

/**
 * Describe a signer split. Human, custodial and no-human-signer counts are
 * always shown (zero included) so the absence of human review is visible;
 * unlabelled, gate and unsigned administrative decisions only when present.
 */
export function formatSigners(s: RawSignerCounts): string {
  const parts = [
    `${s.human} human`,
    `${s.custodial} custodial`,
    `${s.no_human_signer} no human signer`,
  ];
  if (s.unlabelled > 0) parts.push(`${s.unlabelled} unlabelled`);
  if (s.system > 0) parts.push(`${s.system} system gate`);
  if (typeof s.unsigned_administrative === 'number' && s.unsigned_administrative > 0) {
    parts.push(`${s.unsigned_administrative} unsigned administrative`);
  }
  return `signed: ${parts.join(' · ')}`;
}

/**
 * Unwrap the response body. The KPI routes answer through the `StandardResponse`
 * envelope (`{ success, data, … }`), so a fetch may hand us either the envelope
 * or the bare summary. Tolerate both.
 */
export function extractKpiSummary(raw: unknown): RawKpiSummary {
  if (!raw || typeof raw !== 'object') return {};
  const obj = raw as Record<string, unknown>;
  // StandardResponse envelope → the summary lives under `.data`.
  if ('data' in obj && obj.data && typeof obj.data === 'object' && 'tiles' in (obj.data as object)) {
    return obj.data as RawKpiSummary;
  }
  return obj as RawKpiSummary;
}

/** Format a computed value for its KPI (ratio → `×`, index → 2dp). */
export function formatKpiValue(kpi: string, value: number, unit?: string): string {
  if (kpi === 'augmentation_ratio' || unit === 'ratio') {
    return `${value.toFixed(2)}×`;
  }
  // Trust Variance and any index-like KPI: a bounded 0–1 figure.
  return value.toFixed(2);
}

/**
 * Normalise one raw tile into a render model. A tile is treated as computed only
 * when its status says so AND it carries a numeric value — a status of
 * `computed` without a value degrades to awaiting rather than showing a blank
 * or a zero as if it were real.
 */
export function normaliseKpiTile(t: RawKpiTile): KpiTileView {
  const isComputed = t.status === 'computed' && typeof t.value === 'number';
  const signersText = t.signers ? formatSigners(t.signers) : undefined;

  if (!isComputed) {
    return {
      kpi: t.kpi,
      label: t.label,
      computed: false,
      source: t.source,
      awaitingText:
        t.status === 'no_decided_cases' ? 'no human-decided cases' : 'awaiting data source',
      signersText,
    };
  }

  const value = t.value as number;
  const detail =
    typeof t.numerator === 'number' && typeof t.denominator === 'number'
      ? `${t.numerator} ÷ ${t.denominator}`
      : undefined;

  return {
    kpi: t.kpi,
    label: t.label,
    computed: true,
    valueText: formatKpiValue(t.kpi, value, t.unit),
    confidencePct:
      typeof t.confidence === 'number' ? Math.round(t.confidence * 100) : undefined,
    detail,
    sampleCount: t.sample_count,
    snapshotId: t.snapshot_id,
    source: t.source,
    signersText,
  };
}

/** Normalise a raw response (or envelope) into the four render-ready tiles. */
export function normaliseKpiSummary(raw: unknown): KpiTileView[] {
  const summary = extractKpiSummary(raw);
  return (summary.tiles ?? []).map(normaliseKpiTile);
}
