import React from 'react';
import { render, screen, fireEvent } from '@testing-library/react';
import { expect, it } from 'vitest';
import { parseTask, TaskInspector } from '../TaskInspector';

const report = {
  format: 'grounded-task/v1', visibility: 'private',
  nodes: [
    {id: 0, kind: 'concept', detail: {generation: 'test-generation'}, inputs: []},
    {id: 1, kind: 'count', detail: {value: 0}, inputs: [0]},
    {id: 2, kind: 'answer', detail: {result: 'not_asserted'}, inputs: [1]},
  ],
};
it('follows dependencies back to the generation and clears the private result', async () => {
  render(<TaskInspector />);
  fireEvent.change(screen.getByLabelText('Open private task'), {
    target: {files: [{size: 400, text: async () => JSON.stringify(report)}]},
  });
  expect(await screen.findByText('not_asserted')).toBeTruthy();
  fireEvent.click(screen.getByText('#1 count'));
  fireEvent.click(screen.getByText('#0 concept'));
  expect(screen.getByText('test-generation')).toBeTruthy();
  fireEvent.click(screen.getByText('Clear'));
  expect(screen.queryByText('test-generation')).toBeNull();
});
it('rejects cycles, public imports and nested detail values', () => {
  for (const bad of [{inputs: [1]}, {detail: {x: {}}}]) {
    expect(() => parseTask(JSON.stringify({...report, nodes: report.nodes.map((n,i) => i === 1 ? {...n, ...bad} : n)}))).toThrow();
  }
  expect(() => parseTask(JSON.stringify({...report, visibility: 'public'}))).toThrow();
});
