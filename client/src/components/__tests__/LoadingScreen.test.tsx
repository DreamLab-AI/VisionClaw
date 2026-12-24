import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { LoadingScreen, StartupError } from '../LoadingScreen';

describe('the screens before the graph', () => {
  it('announces what is loading', () => {
    render(<LoadingScreen message="Loading the graph" />);
    expect(screen.getByRole('status').textContent).toBe('Loading the graph');
  });

  it('announces a failed start with its reason and a way to try again', () => {
    render(<StartupError reason="The settings could not be read" />);
    const alert = screen.getByRole('alert');
    expect(alert.textContent).toContain('VisionClaw could not start');
    expect(alert.textContent).toContain('The settings could not be read');
    expect(screen.getByRole('button', { name: 'Reload the page' })).toBeTruthy();
  });
});
