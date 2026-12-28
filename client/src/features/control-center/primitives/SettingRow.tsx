/**
 * SettingRow — type-dispatch to the concrete control for one RegistryField.
 * design-spec.md §2, §5.2, §9.1.
 *
 * Row layout: label (11px) + description tooltip + power-user lock, control
 * dispatched by `field.type`. Honors `showWhen` against `localValues`.
 * data-testid lives on the control's underlying native element, computed
 * here per the §9.1 convention and passed down as a prop.
 */

import React from 'react';
import { Lock, Info, Users, Cloud, Monitor } from 'lucide-react';
import type { RegistryField, SettingScope } from '../registry/types';
import { scopeForField, SCOPE_TEXT } from '../registry/manifest';
import { ABOVE_0, LAYOUT_MODE_PATH, PHYSICS_PREFIX, actingValue, physicsField } from '../registry/physicsSettings';
import { actingField } from '../registry/nodeSizePair';
import { useLargestSet } from '../../graph/state/largestSet';
import { useSettingField } from '../hooks/useSettingField';
import { useSettingsStore } from '../../../store/settingsStore';
import { Tooltip, TooltipProvider } from '../../design-system/components/Tooltip';
import { SettingSlider } from './SettingSlider';
import { SettingToggle } from './SettingToggle';
import { SettingColor } from './SettingColor';
import { SettingSelect } from './SettingSelect';
import { SettingText } from './SettingText';
import { SettingAction } from './SettingAction';
import { NostrAuthControl } from './NostrAuthControl';
import { RendererInfo } from './RendererInfo';
import { NodeFilterCount } from './NodeFilterCount';
import '../styles/control-center.css';
import { isUnsettablePath } from '../../../api/settings/schemaMappings';

export interface SettingRowProps {
  field: RegistryField;
  groupId: string;
  /** Values for this group's transient localKey fields, keyed by localKey. */
  localValues?: Record<string, unknown>;
  onLocalChange?: (localKey: string, value: unknown) => void;
  disabled?: boolean;
}

export function testIdFor(field: RegistryField, groupId: string): string {
  return field.path ? `setting-${field.path}` : `setting-${field.sourceGroup ?? groupId}.${field.key}`;
}

const SCOPE_ICON: Record<SettingScope, typeof Users> = { shared: Users, server: Cloud, browser: Monitor };
const SCOPE_SHORT: Record<SettingScope, string> = { shared: 'Layout · everyone', server: 'Everyone', browser: 'Browser' };

/**
 * Where this setting is stored (ADR-2189 §2). Anything saved on the server reaches
 * every viewer, so shared-layout and server rows show text ("Layout · everyone",
 * "Everyone"); browser-only rows show a quiet icon. The full text is on hover and
 * in the accessible name.
 */
export const ScopeBadge: React.FC<{ scope: SettingScope; testId: string }> = ({ scope, testId }) => {
  const Icon = SCOPE_ICON[scope];
  return (
    <span
      className="cc-scope-badge"
      data-scope={scope}
      data-testid={`${testId}-scope`}
      role="img"
      aria-label={SCOPE_TEXT[scope]}
      title={SCOPE_TEXT[scope]}
    >
      <Icon size={9} aria-hidden="true" />
      {scope !== 'browser' && <span>{SCOPE_SHORT[scope]}</span>}
    </span>
  );
};

const NO_HEADER_TYPES = new Set(['action-button', 'nostr-button', 'readonly']);

export const SettingRow: React.FC<SettingRowProps> = ({ field: declared, groupId, localValues, onLocalChange, disabled }) => {
  // One control may stand for two stored numbers; it shows the one that acts.
  const field = actingField(declared, useLargestSet());
  // Rules-of-hooks safe: `field` is stable for the lifetime of this row, so
  // calling useSettingField unconditionally (with '' when unused) never
  // changes the number/order of hooks across renders.
  const [storeValue, setStoreValue] = useSettingField<unknown>(field.path ?? '');
  const [elseValue] = useSettingField<unknown>(field.elseFrom ?? '');
  // Power-user gating mirrors UnifiedSettingsTabContent.canWrite() exactly:
  // power-user-only fields are read-only until an authenticated power user
  // is present; local settings are otherwise always writable.
  const isPowerUser = useSettingsStore((s) => s.isPowerUser);
  const [gate] = useSettingField<unknown>(field.actsWhen?.path ?? '');
  const [layoutMode] = useSettingField<unknown>(field.zeroIs || field.actsWhen?.equals === ABOVE_0 ? LAYOUT_MODE_PATH : '');
  // A value that has not loaded yet counts as shipped.
  const gateHolds = field.actsWhen?.equals === ABOVE_0
    ? actingValue(physicsField(field.actsWhen.path.slice(PHYSICS_PREFIX.length)).zeroIs, Number(gate) || 0, layoutMode) > 0
    : typeof field.actsWhen?.equals === 'string' ? gate === field.actsWhen.equals : (typeof gate === 'boolean' ? gate : field.actsWhen?.shipped !== false) === field.actsWhen?.equals;
  const inactiveReason = field.actsWhen && !gateHolds ? field.actsWhen.otherwise : null;

  if (field.showWhen) {
    const current = localValues?.[field.showWhen.localKey];
    if (current !== field.showWhen.equals) return null;
  }

  const isLocal = !!field.localKey;
  const value = isLocal ? localValues?.[field.localKey as string] : storeValue ?? (elseValue || field.default);
  const setValue = isLocal
    ? (v: unknown) => onLocalChange?.(field.localKey as string, v)
    : setStoreValue;

  const acting = field.zeroIs && typeof value === 'number' ? actingValue(field.zeroIs, value, layoutMode) : value;

  const testId = testIdFor(declared, groupId);
  const isWritable = !disabled && (!field.isPowerUserOnly || isPowerUser);

  const header = !NO_HEADER_TYPES.has(field.type) && (
    <div className="cc-row-header">
      <div className="cc-row-label-group">
        <label htmlFor={testId} className="cc-field-label">
          {field.label}
        </label>
        {field.description && (
          <TooltipProvider delayDuration={300}>
            <Tooltip content={field.description}>
              <span tabIndex={-1}>
                <Info size={10} className="text-muted-foreground" aria-hidden="true" />
              </span>
            </Tooltip>
          </TooltipProvider>
        )}
        {field.isPowerUserOnly && <Lock size={10} className="text-amber-500" aria-label="Power user only" />}
      </div>
      <ScopeBadge scope={scopeForField(field)} testId={testId} />
    </div>
  );

  const renderControl = () => {
    switch (field.type) {
      case 'slider':
        return (
          <SettingSlider
            field={field}
            testId={testId}
            value={typeof value === 'number' ? value : Number(value) || 0}
            onChange={(v) => setValue(v)}
            disabled={disabled}
          />
        );
      case 'toggle':
        return (
          <SettingToggle
            field={field}
            testId={testId}
            checked={!!value}
            onChange={(v) => setValue(v)}
            disabled={disabled}
          />
        );
      case 'color':
        return (
          <SettingColor
            field={field}
            testId={testId}
            value={typeof value === 'string' && value ? value : undefined}
            onChange={(v) => setValue(v)}
            disabled={disabled}
            onClear={field.path && isUnsettablePath(field.path) && typeof storeValue === 'string' && storeValue
              ? () => setValue(undefined)
              : undefined}
          />
        );
      case 'select':
        return (
          <SettingSelect
            field={field}
            testId={testId}
            value={typeof value === 'string' ? value : field.options?.[0] ?? ''}
            onChange={(v) => setValue(v)}
            disabled={disabled}
          />
        );
      case 'text':
        return (
          <SettingText
            field={field}
            testId={testId}
            value={typeof value === 'string' ? value : ''}
            onChange={(v) => setValue(v)}
            disabled={disabled}
          />
        );
      case 'action-button':
        return <SettingAction field={field} testId={testId} localValues={localValues} disabled={disabled} />;
      case 'nostr-button':
        return <NostrAuthControl field={field} testId={testId} />;
      case 'readonly':
        return field.readout === 'nodeFilterCount'
          ? <NodeFilterCount field={field} testId={testId} />
          : <RendererInfo field={field} testId={testId} />;
      default:
        return null;
    }
  };

  return (
    <div
      className="cc-row"
      data-idle={inactiveReason ? '' : undefined}
      style={{ opacity: isWritable ? 1 : 0.5, pointerEvents: isWritable ? 'auto' : 'none' }}
    >
      {header}
      {renderControl()}
      {acting !== value && (
        <p className="cc-helper-text" data-testid={`acting-${testId}`}>
          0 leaves it to the layout mode: {String(acting)} acts
        </p>
      )}
      {inactiveReason && (
        <p className="cc-helper-text" data-testid={`inactive-${testId}`}>{inactiveReason}</p>
      )}
    </div>
  );
};

SettingRow.displayName = 'SettingRow';

export default SettingRow;
