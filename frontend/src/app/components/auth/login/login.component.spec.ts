import { ComponentFixture, TestBed } from '@angular/core/testing';
import { Meta } from '@angular/platform-browser';
import { ActivatedRoute, Router } from '@angular/router';
import { TranslateModule } from '@ngx-translate/core';
import { of } from 'rxjs';
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { LoginComponent } from './login.component';
import { AuthService } from '../../../services/auth.service';
import {
  clearPendingPublicPlanSave,
  setPendingPublicPlanSave
} from '../../../services/public-plans/pending-public-plan-save';

const origin = 'http://localhost:4200';

describe('LoginComponent', () => {
  let authService: { loadCurrentUser: ReturnType<typeof vi.fn> };
  let router: { navigateByUrl: ReturnType<typeof vi.fn> };
  let queryParamMap: { get: ReturnType<typeof vi.fn> };
  let fixture: ComponentFixture<LoginComponent>;
  let meta: Meta;

  beforeEach(async () => {
    authService = {
      loadCurrentUser: vi.fn(() => of({ id: 1 }))
    };
    router = {
      navigateByUrl: vi.fn(() => Promise.resolve(true))
    };
    queryParamMap = { get: vi.fn(() => null) };

    vi.stubGlobal('window', {
      location: { href: `${origin}/login`, pathname: '/login', origin }
    });

    await TestBed.configureTestingModule({
      imports: [LoginComponent, TranslateModule.forRoot()],
      providers: [
        { provide: AuthService, useValue: authService },
        { provide: Router, useValue: router },
        {
          provide: ActivatedRoute,
          useValue: {
            snapshot: { queryParamMap }
          }
        }
      ]
    }).compileComponents();

    meta = TestBed.inject(Meta);
  });

  afterEach(() => {
    clearPendingPublicPlanSave();
    vi.unstubAllGlobals();
  });

  function createAndInit(): void {
    fixture = TestBed.createComponent(LoginComponent);
    fixture.detectChanges();
  }

  it('redirects logged-in user to /plans when return_to is absent', () => {
    createAndInit();
    expect(router.navigateByUrl).toHaveBeenCalledWith('/plans', { replaceUrl: true });
  });

  it('renders Google branded sign-in button', () => {
    authService.loadCurrentUser.mockReturnValue(of(null));
    queryParamMap.get.mockReturnValue(null);
    createAndInit();
    expect(fixture.nativeElement.querySelector('.login-button--google')).toBeTruthy();
    expect(fixture.nativeElement.querySelector('.login-button__google-icon')).toBeTruthy();
  });

  it('redirects logged-in user using return_to query', () => {
    const resultsUrl = `${origin}/public-plans/results?planId=1`;
    queryParamMap.get.mockReturnValue(resultsUrl);

    createAndInit();

    expect(router.navigateByUrl).toHaveBeenCalledWith('/public-plans/results?planId=1', {
      replaceUrl: true
    });
  });

  it('redirects logged-in user through _post_login hub in return_to', () => {
    const hub = `${origin}/?_post_login=${encodeURIComponent('/plans?handoff=1')}`;
    queryParamMap.get.mockImplementation((key: string) =>
      key === 'return_to' ? hub : null
    );

    createAndInit();

    expect(router.navigateByUrl).toHaveBeenCalledWith('/plans?handoff=1', {
      replaceUrl: true
    });
  });

  it('encodes OAuth return_to for public plan results on the sign-in form', () => {
    authService.loadCurrentUser.mockReturnValue(of(null));
    const resultsUrl = `${origin}/public-plans/results?planId=55`;
    queryParamMap.get.mockImplementation((key: string) =>
      key === 'return_to' ? resultsUrl : null
    );

    createAndInit();

    const action = fixture.nativeElement
      .querySelector('form.google-oauth-form')
      ?.getAttribute('action') as string;
    expect(decodeURIComponent(action)).toContain(resultsUrl);
  });

  it('sets robots noindex meta while displayed for unauthenticated users', () => {
    authService.loadCurrentUser.mockReturnValue(of(null));
    createAndInit();
    expect(meta.getTag('name="robots"')?.content).toBe('noindex');
  });

  it('removes robots noindex on destroy', () => {
    authService.loadCurrentUser.mockReturnValue(of(null));
    createAndInit();
    fixture.destroy();
    expect(meta.getTag('name="robots"')).toBeNull();
  });

  it('shows i18n error banner when error query param is present', () => {
    authService.loadCurrentUser.mockReturnValue(of(null));
    queryParamMap.get.mockImplementation((key: string) =>
      key === 'error' ? 'oauth_denied' : null
    );

    createAndInit();

    const banner = fixture.nativeElement.querySelector('[role="alert"]');
    expect(banner).toBeTruthy();
    expect(banner.textContent).toContain('auth.login.errors.oauth_denied');
  });

  it('does not show error banner when error query param is absent', () => {
    authService.loadCurrentUser.mockReturnValue(of(null));
    queryParamMap.get.mockReturnValue(null);

    createAndInit();

    expect(fixture.nativeElement.querySelector('[role="alert"]')).toBeNull();
  });

  describe('public plan auto-save context banner', () => {
    beforeEach(() => {
      authService.loadCurrentUser.mockReturnValue(of(null));
    });

    it('shows banner when return_to targets public-plans results', () => {
      queryParamMap.get.mockImplementation((key: string) =>
        key === 'return_to' ? `${origin}/public-plans/results?planId=123` : null
      );

      createAndInit();

      expect(fixture.nativeElement.querySelector('.login-context-banner')).toBeTruthy();
    });

    it('shows banner when pending public plan save exists without return_to', () => {
      queryParamMap.get.mockReturnValue(null);
      setPendingPublicPlanSave(99);

      createAndInit();

      expect(fixture.nativeElement.querySelector('.login-context-banner')).toBeTruthy();
    });

    it('hides banner on normal login without return_to or pending save', () => {
      queryParamMap.get.mockReturnValue(null);

      createAndInit();

      expect(fixture.nativeElement.querySelector('.login-context-banner')).toBeNull();
    });
  });

  it('renders reassurance and benefits with Google sign-in above benefits', () => {
    authService.loadCurrentUser.mockReturnValue(of(null));
    queryParamMap.get.mockReturnValue(null);

    createAndInit();

    const root = fixture.nativeElement as HTMLElement;
    const oauthForm = root.querySelector('.google-oauth-form');
    const reassurance = root.querySelector('.login-reassurance');
    const benefits = root.querySelector('.login-benefits');

    expect(reassurance).toBeTruthy();
    expect(benefits).toBeTruthy();
    expect(oauthForm).toBeTruthy();
    expect(oauthForm!.compareDocumentPosition(benefits!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });
});

describe('LoginComponent in-app browser guidance', () => {
  let authService: { loadCurrentUser: ReturnType<typeof vi.fn> };
  let queryParamMap: { get: ReturnType<typeof vi.fn> };
  let fixture: ComponentFixture<LoginComponent>;

  beforeEach(async () => {
    authService = { loadCurrentUser: vi.fn(() => of(null)) };
    queryParamMap = { get: vi.fn(() => null) };

    vi.stubGlobal('window', {
      location: { href: `${origin}/login`, pathname: '/login', origin }
    });
    vi.stubGlobal('navigator', {
      userAgent: 'Mozilla/5.0 (iPhone; CPU iPhone OS 16_0 like Mac OS X) Line/13.0.0',
      clipboard: { writeText: vi.fn().mockResolvedValue(undefined) }
    });

    await TestBed.configureTestingModule({
      imports: [LoginComponent, TranslateModule.forRoot()],
      providers: [
        { provide: AuthService, useValue: authService },
        { provide: Router, useValue: { navigateByUrl: vi.fn(() => Promise.resolve(true)) } },
        {
          provide: ActivatedRoute,
          useValue: { snapshot: { queryParamMap } }
        }
      ]
    }).compileComponents();

    fixture = TestBed.createComponent(LoginComponent);
    fixture.detectChanges();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    clearPendingPublicPlanSave();
  });

  it('shows in-app browser banner when Line WebView is detected', () => {
    expect(fixture.nativeElement.querySelector('.login-in-app-banner')).toBeTruthy();
  });

  it('copies login page URL and shows copy success status', async () => {
    const writeText = vi.mocked(navigator.clipboard!.writeText);
    const copyButton = fixture.nativeElement.querySelector(
      '.login-in-app-banner__copy'
    ) as HTMLButtonElement;

    await copyButton.click();
    await fixture.whenStable();

    expect(writeText).toHaveBeenCalledWith(`${origin}/login`);
    expect(fixture.nativeElement.querySelector('.login-in-app-banner__copy-status')).toBeTruthy();
  });

  it('does not show copy success when clipboard write fails', async () => {
    vi.mocked(navigator.clipboard!.writeText).mockRejectedValueOnce(new Error('denied'));
    const copyButton = fixture.nativeElement.querySelector(
      '.login-in-app-banner__copy'
    ) as HTMLButtonElement;

    await copyButton.click();
    await fixture.whenStable();
    fixture.detectChanges();

    expect(fixture.nativeElement.querySelector('.login-in-app-banner__copy-status')).toBeNull();
  });
});
