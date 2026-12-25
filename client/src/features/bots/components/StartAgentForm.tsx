import React, { useState } from 'react';
import { Button } from '../../design-system/components/Button';
import { createLogger } from '../../../utils/loggerConfig';
import { sessionEpoch } from '@/services/session';
import { useUnsavedWork } from '@/services/unsavedWork';
import { unifiedApiClient } from '../../../services/api/UnifiedApiClient';
import { STARTING_TAKES_EDITOR, certainlyNot, statusOf, useIsViewer } from '../agentOrders';

const logger = createLogger('StartAgentForm');

/** The kind of agent that `/bots/submit-task` starts for this form. */
const NEW_AGENT_TYPE = 'researcher';
const POLL_MS = 2_000;
const POLL_FOR_MS = 300_000;

type Phase = 'idle' | 'starting' | 'running' | 'completed' | 'unknown' | 'error';
const NOT_KNOWN = 'It is not known whether a new agent was started. Look at the list of agents before you start another one.';

const TONE: Record<Phase, string> = {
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
  const [text, setText] = useState('');
  const [task, setTask] = useState<{ phase: Phase; id?: string; message?: string }>({ phase: 'idle' });
  const isViewer = useIsViewer();
  const busy = task.phase === 'starting' || task.phase === 'running';
  // Once handed in, its text stays in the box for a while.
  useUnsavedWork(text.trim() && !busy && task.phase !== 'completed' ? 'a task for a new agent' : null);

  /** Ask after the new agent until it ends, the person leaves, or nobody can say any more. */
  const follow = (id: string) => {
    const epoch = sessionEpoch();
    const until = Date.now() + POLL_FOR_MS;
    const poll = setInterval(async () => {
      if (epoch !== sessionEpoch()) { clearInterval(poll); return; }
      const lost = () => {
        clearInterval(poll);
        setText('');
        setTask({ phase: 'idle', id, message: 'No more news of the new agent here. The list of agents says whether it is still at work.' });
      };
      if (Date.now() > until) { lost(); return; }
      try {
        const { status } = (await unifiedApiClient.get(`/bots/task-status/${id}`)).data;
        if (status === 'completed') {
          clearInterval(poll);
          setTask({ phase: 'completed', id, message: 'The new agent has finished.' });
          setTimeout(() => {
            setText('');
            setTask({ phase: 'idle' });
          }, 3000);
        } else if (status === 'failed' || status === 'error' || status === 'stopped') {
          clearInterval(poll);
          setTask({ phase: 'error', id, message: status === 'stopped' ? 'The new agent was stopped.' : 'The new agent failed.' });
        }
      } catch (error) {
        logger.error('Failed to poll task status:', error);
        lost();
      }
    }, POLL_MS);
  };

  /** Why no agent can be named: there is none, or nobody knows. */
  const failed = (error: { status?: number; data?: unknown }) => {
    if (!certainlyNot(error, 'started')) { setTask({ phase: 'unknown', message: NOT_KNOWN }); return; }
    const status = statusOf(error);
    const why = status === 403 ? ` ${STARTING_TAKES_EDITOR}` : status === 401 ? ' You are not signed in.' : '';
    setTask({ phase: 'error', message: `No new agent was started.${why}` });
  };

  const start = async () => {
    setTask({ phase: 'starting', message: 'Starting a new agent…' });
    try {
      const response = (await unifiedApiClient.post('/bots/submit-task', { task: text, agentType: NEW_AGENT_TYPE })).data;
      if (!response?.taskId) {
        failed({ data: response });
        return;
      }
      setTask({ phase: 'running', id: response.taskId, message: `A new ${NEW_AGENT_TYPE} has started on this task.` });
      follow(response.taskId);
    } catch (error) {
      logger.error('Failed to start an agent:', error);
      failed((error ?? {}) as { status?: number; data?: unknown });
    }
  };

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
          onChange={(e) => setText(e.target.value)}
          disabled={busy || isViewer}
        />
      </label>
      <Button className="w-full" disabled={isViewer || !text.trim() || busy || task.phase === 'completed'} onClick={() => void start()}>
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
