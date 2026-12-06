import { TestBed } from '@angular/core/testing';
import { provideRouter, Router, UrlTree } from '@angular/router';
import { provideHttpClient } from '@angular/common/http';
import { provideHttpClientTesting, HttpTestingController } from '@angular/common/http/testing';
import { TranslateModule } from '@ngx-translate/core';
import { of } from 'rxjs';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from './app';
import { AuthService } from './services/auth.service';
import { AppFatalErrorService } from './core/errors/app-fatal-error.service';
import { DAEMON_WAKEUP_PATH } from './core/daemon-warmup/ping-daemon-wakeup';
import { POST_LOGIN_QUERY_PARAM } from './core/auth/login-auth-urls';
import { FlashMessageService } from './services/flash-message.service';
import { GoogleAnalyticsService } from './services/google-analytics.service';
import { LoadNavOverdueBadgeUseCase } from './usecase/nav/load-nav-overdue-badge.usecase';
import {
  clearPendingPublicPlanSave,
  setPendingPublicPlanSave
} from './services/public-plans/pending-public-plan-save';

type AuthUser = { id: number };

interface AppTestBedOptions {
  routerUrl?: string;
  authUser?: AuthUser | null;
}

async function setupAppTestBed(options: AppTestBedOptions = {}) {
  const routerUrl = options.routerUrl ?? '/';
  const authUser = options.authUser === undefined ? null : options.authUser;
  const trackAdsConversion = vi.fn();
  const loadNavOverdueBadgeExecute = vi.fn();

  await TestBed.configureTestingModule({
    imports: [App, TranslateModule.forRoot()],
    providers: [
      provideRouter([]),
      provideHttpClient(),
      provideHttpClientTesting(),
      {
        provide: AuthService,
        useValue: {
          user: () => authUser,
          loading: () => false,
          sessionUnavailable: () => false,
          databaseWarming: () => false,
          loadCurrentUser: () => of(authUser),
          retryLoadCurrentUser: () => of(authUser),
          logout: () => of(undefined)
        }
      },
      {
        provide: GoogleAnalyticsService,
        useValue: {
          applyStoredConsent: vi.fn(),
          updateConsent: vi.fn(),
          trackPageView: vi.fn(),
          trackAdsConversion
        }
      },
      {
        provide: LoadNavOverdueBadgeUseCase,
        useValue: { execute: loadNavOverdueBadgeExecute }
      }
    ]
  }).compileComponents();

  const router = TestBed.inject(Router);
  vi.spyOn(router, 'navigateByUrl').mockResolvedValue(true);
  vi.spyOn(router, 'url', 'get').mockReturnValue(routerUrl);
  const flashShow = vi.spyOn(TestBed.inject(FlashMessageService), 'show');

  return { router, flashShow, trackAdsConversion, loadNavOverdueBadgeExecute };
}

function flushDaemonWakeup(): void {
  TestBed.inject(HttpTestingController)
    .match(DAEMON_WAKEUP_PATH)
    .forEach((req) => req.flush({ status: 'ok', daemon: { ready: true } }));
}

type WindowWithAds = Window & { GOOGLE_ADS_LOGIN_CONVERSION_SEND_TO?: string };

describe('App', () => {
  let previousAdsSendTo: string | undefined;

  beforeEach(() => {
    const win = window as WindowWithAds;
    previousAdsSendTo = win.GOOGLE_ADS_LOGIN_CONVERSION_SEND_TO;
    win.GOOGLE_ADS_LOGIN_CONVERSION_SEND_TO = '';
  });

  afterEach(() => {
    clearPendingPublicPlanSave();
    const win = window as WindowWithAds;
    if (previousAdsSendTo === undefined) {
      delete win.GOOGLE_ADS_LOGIN_CONVERSION_SEND_TO;
    } else {
      win.GOOGLE_ADS_LOGIN_CONVERSION_SEND_TO = previousAdsSendTo;
    }
    TestBed.resetTestingModule();
  });

  it('should create the app', async () => {
    await setupAppTestBed();
    const fixture = TestBed.createComponent(App);
    expect(fixture.componentInstance).toBeTruthy();
    flushDaemonWakeup();
  });

  it('requests daemon wakeup once on init', async () => {
    await setupAppTestBed();
    const fixture = TestBed.createComponent(App);
    fixture.detectChanges();
    const httpMock = TestBed.inject(HttpTestingController);
    const reqs = httpMock.match(DAEMON_WAKEUP_PATH);
    expect(reqs.length).toBe(1);
    expect(reqs[0].request.method).toBe('GET');
    reqs[0].flush({ status: 'ok', daemon: { ready: true } });
    httpMock.verify();
  });

  it('should render navbar', async () => {
    await setupAppTestBed();
    const fixture = TestBed.createComponent(App);
    fixture.detectChanges();
    flushDaemonWakeup();
    expect((fixture.nativeElement as HTMLElement).querySelector('app-navbar')).toBeTruthy();
  });

  it('should render skip link targeting main content', async () => {
    await setupAppTestBed();
    const fixture = TestBed.createComponent(App);
    fixture.detectChanges();
    flushDaemonWakeup();
    const skipLink = (fixture.nativeElement as HTMLElement).querySelector('a.skip-link');
    expect(skipLink).toBeTruthy();
    expect(skipLink?.getAttribute('href')).toBe('#main-content');
  });

  it('should expose main landmark with id main-content for skip navigation', async () => {
    await setupAppTestBed();
    const fixture = TestBed.createComponent(App);
    fixture.detectChanges();
    flushDaemonWakeup();
    const main = (fixture.nativeElement as HTMLElement).querySelector('main.app-main');
    expect(main?.id).toBe('main-content');
    expect(main?.getAttribute('tabindex')).toBe('-1');
  });

  it('should render error fallback overlay when a fatal error is recorded', async () => {
    await setupAppTestBed();
    TestBed.inject(AppFatalErrorService).setFatalError(new Error('boom'));
    const fixture = TestBed.createComponent(App);
    fixture.detectChanges();
    flushDaemonWakeup();
    const compiled = fixture.nativeElement as HTMLElement;

    expect(compiled.querySelector('app-error-fallback.app-error-fallback-overlay')).toBeTruthy();
    expect(compiled.querySelector('app-navbar')).toBeTruthy();
    expect(compiled.querySelector('router-outlet')).toBeTruthy();
  });

  describe('OAuth landing query consumption', () => {
    it('shows login success flash and strips _agrr_oauth when user has no pending public plan save', async () => {
      const { router, flashShow, trackAdsConversion } = await setupAppTestBed({
        routerUrl: '/?_agrr_oauth=1',
        authUser: { id: 1 }
      });

      const fixture = TestBed.createComponent(App);
      fixture.detectChanges();
      flushDaemonWakeup();
      await vi.waitFor(() => expect(flashShow).toHaveBeenCalled());

      expect(flashShow).toHaveBeenCalledWith({
        type: 'success',
        text: 'auth.flash.login_success'
      });
      expect(trackAdsConversion).not.toHaveBeenCalled();
      expect(router.navigateByUrl).toHaveBeenCalled();
      const navigateByUrl = vi.mocked(router.navigateByUrl);
      const lastCall = navigateByUrl.mock.calls.at(-1);
      expect(lastCall).toBeDefined();
      const tree = lastCall![0] as UrlTree;
      expect(tree.queryParams['_agrr_oauth']).toBeUndefined();
    });

    it('skips login success flash when a pending public plan save exists', async () => {
      setPendingPublicPlanSave(7);
      const { flashShow } = await setupAppTestBed({
        routerUrl: '/?_agrr_oauth=1',
        authUser: { id: 1 }
      });

      const fixture = TestBed.createComponent(App);
      fixture.detectChanges();
      flushDaemonWakeup();
      await new Promise((resolve) => setTimeout(resolve, 0));

      expect(flashShow).not.toHaveBeenCalled();
    });

    it('navigates to _post_login target and drops both OAuth query params', async () => {
      const postLoginPath = '/public-plans/results?planId=5';
      const { router } = await setupAppTestBed({
        routerUrl: `/?_agrr_oauth=1&${POST_LOGIN_QUERY_PARAM}=${encodeURIComponent(postLoginPath)}`,
        authUser: { id: 1 }
      });

      const fixture = TestBed.createComponent(App);
      fixture.detectChanges();
      flushDaemonWakeup();
      await vi.waitFor(() => expect(router.navigateByUrl).toHaveBeenCalled());

      const navigateByUrl = vi.mocked(router.navigateByUrl);
      const lastCall = navigateByUrl.mock.calls.at(-1);
      expect(lastCall).toBeDefined();
      expect((lastCall![0] as UrlTree).toString()).toBe(postLoginPath);
      expect(lastCall![1]).toEqual({ replaceUrl: true });
    });

    it('fires Google Ads conversion when send_to is configured', async () => {
      (window as WindowWithAds).GOOGLE_ADS_LOGIN_CONVERSION_SEND_TO = 'AW-123/LoginConv';
      const { trackAdsConversion } = await setupAppTestBed({
        routerUrl: '/?_agrr_oauth=1',
        authUser: { id: 42 }
      });

      const fixture = TestBed.createComponent(App);
      fixture.detectChanges();
      flushDaemonWakeup();
      await vi.waitFor(() => expect(trackAdsConversion).toHaveBeenCalled());

      expect(trackAdsConversion).toHaveBeenCalledWith({ send_to: 'AW-123/LoginConv' });
    });

    it('does nothing when OAuth landing query params are absent', async () => {
      const { router, flashShow, trackAdsConversion } = await setupAppTestBed({
        routerUrl: '/plans',
        authUser: { id: 1 }
      });

      const fixture = TestBed.createComponent(App);
      fixture.detectChanges();
      flushDaemonWakeup();
      await new Promise((resolve) => setTimeout(resolve, 0));

      expect(flashShow).not.toHaveBeenCalled();
      expect(trackAdsConversion).not.toHaveBeenCalled();
      expect(router.navigateByUrl).not.toHaveBeenCalled();
    });

    it('navigates to _post_login without requiring _agrr_oauth when user is signed in', async () => {
      const postLoginPath = '/plans/42';
      const { router, flashShow } = await setupAppTestBed({
        routerUrl: `/?${POST_LOGIN_QUERY_PARAM}=${encodeURIComponent(postLoginPath)}`,
        authUser: { id: 1 }
      });

      const fixture = TestBed.createComponent(App);
      fixture.detectChanges();
      flushDaemonWakeup();
      await vi.waitFor(() => expect(router.navigateByUrl).toHaveBeenCalled());

      expect(flashShow).not.toHaveBeenCalled();
      const navigateByUrl = vi.mocked(router.navigateByUrl);
      const lastCall = navigateByUrl.mock.calls.at(-1);
      expect((lastCall![0] as UrlTree).toString()).toBe(postLoginPath);
    });

    it('prefixes _post_login target with slash when hub omits it', async () => {
      const { router } = await setupAppTestBed({
        routerUrl: `/?${POST_LOGIN_QUERY_PARAM}=${encodeURIComponent('plans/7')}`,
        authUser: { id: 1 }
      });

      const fixture = TestBed.createComponent(App);
      fixture.detectChanges();
      flushDaemonWakeup();
      await vi.waitFor(() => expect(router.navigateByUrl).toHaveBeenCalled());

      const lastCall = vi.mocked(router.navigateByUrl).mock.calls.at(-1);
      expect((lastCall![0] as UrlTree).toString()).toBe('/plans/7');
    });

    it('strips _agrr_oauth without flash or ads when session is not loaded yet', async () => {
      const { router, flashShow, trackAdsConversion } = await setupAppTestBed({
        routerUrl: '/?_agrr_oauth=1',
        authUser: null
      });

      const fixture = TestBed.createComponent(App);
      fixture.detectChanges();
      flushDaemonWakeup();
      await vi.waitFor(() => expect(router.navigateByUrl).toHaveBeenCalled());

      expect(flashShow).not.toHaveBeenCalled();
      expect(trackAdsConversion).not.toHaveBeenCalled();
      const tree = vi.mocked(router.navigateByUrl).mock.calls.at(-1)![0] as UrlTree;
      expect(tree.queryParams['_agrr_oauth']).toBeUndefined();
    });

    it('does not follow _post_login when the session is not signed in', async () => {
      const { router } = await setupAppTestBed({
        routerUrl: `/?${POST_LOGIN_QUERY_PARAM}=${encodeURIComponent('/plans')}`,
        authUser: null
      });

      const fixture = TestBed.createComponent(App);
      fixture.detectChanges();
      flushDaemonWakeup();
      await new Promise((resolve) => setTimeout(resolve, 0));

      expect(router.navigateByUrl).not.toHaveBeenCalled();
    });
  });
});