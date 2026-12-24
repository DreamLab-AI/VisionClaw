import React from 'react';
import './LoadingScreen.css';

interface LoadingScreenProps {
  message?: string;
}

export const LoadingScreen: React.FC<LoadingScreenProps> = ({
  message = 'Loading...'
}) => {
  return (
    <div className="loading-screen">
      <div className="loading-container" role="status">
        <div className="loading-spinner" aria-hidden="true"></div>
        <p className="loading-message">{message}</p>
      </div>
    </div>
  );
};

/** The application could not start: what the browser said, and the one thing to try. */
export const StartupError: React.FC<{ reason?: string }> = ({ reason }) => (
  <div className="loading-screen">
    <div className="loading-container" role="alert">
      <h1 className="loading-message">VisionClaw could not start</h1>
      <p className="loading-detail">{reason || 'The browser gave no reason.'}</p>
      <button type="button" className="loading-action" onClick={() => window.location.reload()}>Reload the page</button>
    </div>
  </div>
);
