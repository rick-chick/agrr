import { HttpClient } from '@angular/common/http';
import { Subscription } from 'rxjs';

export const DAEMON_WAKEUP_PATH = '/api/v1/daemon/wakeup';

/**
 * Fire-and-forget: wake Cloud Run and hold CPU until the agrr daemon socket is ready when possible.
 */
export function pingDaemonWakeup(
  http: HttpClient,
  baseUrl: string,
  _onError?: (err: unknown) => void
): Subscription {
  return http
    .get(`${baseUrl}${DAEMON_WAKEUP_PATH}`, { withCredentials: true })
    .subscribe({ error: () => {} });
}