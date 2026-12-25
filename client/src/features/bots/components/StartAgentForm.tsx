import React, { useEffect } from 'react';
import { Button } from '../../design-system/components/Button';
import { useUnsavedWork } from '@/services/unsavedWork';
import { STARTING_TAKES_EDITOR, useIsViewer } from '../agentOrders';
import { NEW_AGENT_TYPE, orderStart, resumeStart, setStartText, useStartOrder, type StartOrder } from '../startOrder';

const TONE: Record<StartOrder['phase'], string> = {
  idle: 'bg-muted text-muted-foreground',
  starting: 'bg-sky-500/10 text-sky-300',
  running: 'bg-sky-500/10 text-sky-300',
  completed: 'bg-emerald-500/10 text-emerald-300',
  unknown: 'bg-amber-500/10 text-amber-300',
  error: 'bg-red-500/10 text-red-300',
};

/**
 * Starts a new agent with a task. The route names no agent that is already at work, so nothing here may
 * read as if one of them, such as the selected one, were given the text.
 */
export const StartAgentForm: React.FC = () => {
  const task = useStartOrder();
  const { text } = task;
  useEffect(resumeStart, []);
  const isViewer = useIsViewer();
  const busy = task.phase === 'starting' || task.phase === 'running';
  // Once handed in, its text stays in the box for a while.
  useUnsavedWork(text.trim() && !busy && task.phase !== 'completed' ? 'a task for a new agent' : null);

  return (
    <section aria-label="Start a new agent" className="mt-4 space-y-2 border-t border-border pt-3">
      <h5 className="font-semibold text-sm">Start a new agent</h5>
      <p id="start-agent-note" className="text-xs text-muted-foreground">
        {isViewer && `${STARTING_TAKES_EDITOR} `}
        This starts another agent, a {NEW_AGENT_TYPE}, with the text below. Agents already at work do not get it, nor does the selected one.
      </p>
      <label className="block text-xs text-muted-foreground">
        Task for the new agent
        <textarea
          className="w-full mt-1 p-2 text-sm text-foreground border border-input bg-background rounded resize-none"
          rows={3}
          aria-describedby="start-agent-note"
          placeholder="What the new agent should do"
          value={text}
          onChange={(e) => setStartText(e.target.value)}
          disabled={busy || isViewer}
        />
      </label>
      <Button className="w-full" disabled={isViewer || !text.trim() || busy || task.phase === 'completed'} onClick={() => void orderStart()}>
        {task.phase === 'starting' ? 'Starting…' : task.phase === 'running' ? 'The new agent is at work' : `Start a new ${NEW_AGENT_TYPE}`}
      </Button>
      {task.message && (
        <div role="status" className={`p-2 rounded text-xs ${TONE[task.phase]}`}>
          {task.message}
          {task.id && <div className="font-mono text-xs opacity-75 mt-1">Task ID: {task.id}</div>}
        </div>
      )}
    </section>
  );
};
