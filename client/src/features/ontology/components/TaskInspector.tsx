import React, { useState } from 'react';

type Step = {
  id: number;
  kind: string;
  inputs: number[];
  detail: Record<string, string | number | boolean>;
};

function object(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === 'object' && !Array.isArray(value);
}

// Local import only. Do not dereference a report's URLs, paths, or source IDs.
export function parseTask(text: string): Step[] {
  const file: unknown = JSON.parse(text);
  if (!object(file) || file.format !== 'grounded-task/v1' || file.visibility !== 'private'
      || !Array.isArray(file.nodes) || file.nodes.length < 3 || file.nodes.length > 203) {
    throw Error('Invalid private task');
  }
  const steps: Step[] = [];
  for (const node of file.nodes) {
    if (!object(node) || node.id !== steps.length || typeof node.kind !== 'string'
        || !['concept', 'episode', 'assertion', 'record', 'count', 'answer'].includes(node.kind)
        || !object(node.detail) || Object.values(node.detail).some(v => !['string','number','boolean'].includes(typeof v))
        || !Array.isArray(node.inputs) || node.inputs.length > 101
        || node.inputs.some(id => !Number.isInteger(id) || id < 0 || id >= steps.length)) {
      throw Error('Invalid task step');
    }
    steps.push(node as Step);
  }
  if (steps[0].kind !== 'concept' || steps[steps.length - 1].kind !== 'answer') {
    throw Error('Missing concept or answer');
  }
  return steps;
}

export function TaskInspector() {
  const [steps, setSteps] = useState<Step[]>([]);
  const [selected, select] = useState(0);
  const [error, setError] = useState(false);
  const [busy, setBusy] = useState(false);
  const step = steps[selected];

  async function load(file: File) {
    setSteps([]);
    setError(false);
    setBusy(true);
    try {
      if (file.size > 8 * 1024 * 1024) throw Error('File too large');
      const parsed = parseTask(await file.text());
      select(parsed.length - 1);
      setSteps(parsed);
    } catch {
      setError(true);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section aria-label="Task evidence" className="space-y-2 p-2 text-sm">
      <h3 className="font-semibold">Task evidence</h3>
      <p>Private JSON stays in this tab. Replay in Loom to check the file. Transcript matches require review.</p>
      <input type="file" aria-label="Open private task" accept=".json" disabled={busy}
        onChange={event => {
          const file = event.target.files?.[0];
          event.target.value = '';
          if (file) void load(file);
        }} />
      {error && <p role="alert">Choose a private grounded-task/v1 file up to 8 MiB.</p>}
      {step && <>
        <div className="flex flex-wrap gap-3">
          <button onClick={() => select(steps.length - 1)}>Answer</button>
          <button onClick={() => select(0)}>Generation</button>
          <button onClick={() => setSteps([])}>Clear</button>
        </div>
        <h4 aria-live="polite">#{selected} {step.kind}</h4>
        <dl className="break-words">
          {Object.entries(step.detail).map(([key, value]) =>
            <div key={key}><dt className="font-semibold">{key}</dt><dd>{String(value)}</dd></div>)}
        </dl>
        {step.inputs.length > 0 && <p>Derived from</p>}
        <div className="flex flex-wrap gap-2">
          {step.inputs.map((id, i) =>
            <button key={i} className="rounded border px-2" onClick={() => select(id)}>#{id} {steps[id].kind}</button>)}
        </div>
      </>}
    </section>
  );
}
