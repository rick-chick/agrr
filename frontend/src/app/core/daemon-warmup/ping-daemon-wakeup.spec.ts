import { HttpClient } from '@angular/common/http';
import { TestBed } from '@angular/core/testing';
import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { vi } from 'vitest';
import { pingDaemonWakeup, DAEMON_WAKEUP_PATH } from './ping-daemon-wakeup';

describe('pingDaemonWakeup', () => {
  let http: HttpClient;
  let httpMock: HttpTestingController;

  beforeEach(() => {
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideHttpClientTesting()]
    });
    http = TestBed.inject(HttpClient);
    httpMock = TestBed.inject(HttpTestingController);
  });

  afterEach(() => {
    httpMock.verify();
  });

  it('issues a single GET to the daemon wakeup endpoint', () => {
    pingDaemonWakeup(http, '');
    const req = httpMock.expectOne(DAEMON_WAKEUP_PATH);
    expect(req.request.method).toBe('GET');
    expect(req.request.withCredentials).toBe(true);
    req.flush({ status: 'ok', daemon: { ready: true } });
  });

  it('swallows HTTP failures without throwing', () => {
    const onError = vi.fn();
    pingDaemonWakeup(http, '', onError);
    const req = httpMock.expectOne(DAEMON_WAKEUP_PATH);
    req.flush('daemon down', { status: 503, statusText: 'Service Unavailable' });
    expect(onError).not.toHaveBeenCalled();
  });
});