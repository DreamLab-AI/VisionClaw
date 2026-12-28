/**
 * SettingColor — native <input type="color"> + hex readout. design-spec.md §2.
 */

import React, { useCallback } from 'react';
import type { RegistryField } from '../registry/types';
import { emitEchoPulse } from '../echo/echoPulseBus';

export interface SettingColorProps {
  field: RegistryField;
  testId: string;
  /** undefined: none is set, and no single colour stands for it */
  value: string | undefined;
  onChange: (value: string) => void;
  disabled?: boolean;
  /** Puts a stored colour back to "not set"; given only while one is stored and may be. */
  onClear?: () => void;
}

export const SettingColor: React.FC<SettingColorProps> = ({ field, testId, value, onChange, disabled, onClear }) => {
  const handleChange = useCallback(
    (e: React.ChangeEvent<HTMLInputElement>) => {
      onChange(e.target.value);
    },
    [onChange]
  );

  const handleCommit = useCallback(() => {
    emitEchoPulse({ origin: 'camera-center', strength: 0.3 });
  }, []);

  return (
    <div className="flex items-center gap-2">
      <input
        type="color"
        id={testId}
        data-testid={testId}
        value={value ?? '#808080'}
        onChange={handleChange}
        onBlur={handleCommit}
        disabled={disabled}
        aria-label={field.label}
        className="h-5 w-9 rounded border border-border cursor-pointer disabled:cursor-not-allowed disabled:opacity-50"
      />
      <span className="cc-value-readout">{value ?? 'not set'}</span>
      {onClear && (
        <button
          type="button"
          onClick={onClear}
          disabled={disabled}
          aria-label={`Clear ${field.label}`}
          title="Put back to not set"
          className="text-[10px] underline text-muted-foreground hover:text-foreground disabled:opacity-50 disabled:cursor-not-allowed"
        >
          Clear
        </button>
      )}
    </div>
  );
};

SettingColor.displayName = 'SettingColor';

export default SettingColor;
