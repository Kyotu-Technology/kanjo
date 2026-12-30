/** What the first-run guide, the dashboard and the Limits page may offer: a demo server refuses to change Claude Code's settings, so only the guide explains and the pages offer nothing. */
export type ConnectState = 'demo' | 'connected' | 'open';

export function connectState(demo: boolean, hooksOn: boolean): ConnectState {
  if (demo) return 'demo';
  return hooksOn ? 'connected' : 'open';
}
