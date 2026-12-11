import { ComponentFixture, TestBed } from '@angular/core/testing';
import { TranslateLoader, TranslateModule } from '@ngx-translate/core';
import { of } from 'rxjs';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SignInContextModalComponent } from './sign-in-context-modal.component';

const origin = 'http://localhost:4200';

const translations = {
  shared: {
    sign_in_context_modal: {
      default_title: 'Sign in free',
      close: 'Close',
      cancel: 'Not now'
    }
  },
  auth: {
    login: {
      auto_save_banner: 'Auto-save banner',
      reassurance: {
        free: 'Free',
        quick_signin: 'Quick',
        google_scopes: 'Email only'
      },
      google_button: 'Sign in with Google',
      dev_login_title: 'Dev login',
      dev_login_as_developer: 'Developer',
      dev_login_as_farmer: 'Farmer',
      dev_login_as_researcher: 'Researcher',
      dev_login_note: 'Dev only'
    }
  }
};

class DummyLoader implements TranslateLoader {
  getTranslation() {
    return of(translations);
  }
}

describe('SignInContextModalComponent', () => {
  let fixture: ComponentFixture<SignInContextModalComponent>;
  let component: SignInContextModalComponent;

  beforeEach(async () => {
    vi.stubGlobal('window', {
      location: { href: `${origin}/public-plans/results?planId=1`, pathname: '/public-plans/results', origin },
      navigator: { userAgent: 'Mozilla/5.0' }
    });
    HTMLDialogElement.prototype.showModal = vi.fn();
    HTMLDialogElement.prototype.close = vi.fn();

    await TestBed.configureTestingModule({
      imports: [
        SignInContextModalComponent,
        TranslateModule.forRoot({
          loader: { provide: TranslateLoader, useClass: DummyLoader }
        })
      ]
    }).compileComponents();

    fixture = TestBed.createComponent(SignInContextModalComponent);
    component = fixture.componentInstance;
    component.returnToUrl = `${origin}/public-plans/results?planId=1`;
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('opens dialog when open input becomes true', () => {
    component.open = true;
    fixture.detectChanges();
    const dialog = fixture.nativeElement.querySelector('dialog') as HTMLDialogElement;
    expect(HTMLDialogElement.prototype.showModal).toHaveBeenCalled();
    expect(dialog.getAttribute('aria-modal')).toBe('true');
  });

  it('renders context title and description when provided', () => {
    component.open = true;
    component.contextTitle = 'Save Hokkaido tomato plan';
    component.contextDescription = 'Keep edits and unlock work records';
    fixture.detectChanges();
    const el: HTMLElement = fixture.nativeElement;
    expect(el.textContent).toContain('Save Hokkaido tomato plan');
    expect(el.textContent).toContain('Keep edits and unlock work records');
  });

  it('shows auto-save notice when showAutoSaveNotice is true', () => {
    component.open = true;
    component.showAutoSaveNotice = true;
    fixture.detectChanges();
    expect(fixture.nativeElement.querySelector('.sign-in-context-modal__auto-save')).toBeTruthy();
  });

  it('posts Google OAuth form with encoded return_to', () => {
    component.open = true;
    fixture.detectChanges();
    const form = fixture.nativeElement.querySelector('form.google-oauth-form') as HTMLFormElement;
    expect(form.method.toLowerCase()).toBe('post');
    expect(form.getAttribute('action')).toMatch(/\/auth\/google_oauth2\?return_to=/);
  });

  it('keeps public plan results as direct OAuth return_to', () => {
    const results = `${origin}/public-plans/results?planId=42`;
    component.returnToUrl = results;
    component.open = true;
    fixture.detectChanges();
    const action = fixture.nativeElement
      .querySelector('form.google-oauth-form')
      ?.getAttribute('action');
    expect(action).toContain(encodeURIComponent(results));
    expect(action).not.toContain('_post_login');
  });

  it('hubs auth-required return_to through _post_login on OAuth start', () => {
    component.returnToUrl = `${origin}/plans?tab=1`;
    component.open = true;
    fixture.detectChanges();
    const action = decodeURIComponent(
      fixture.nativeElement.querySelector('form.google-oauth-form')?.getAttribute('action') ?? ''
    );
    expect(action).toContain('_post_login=');
    expect(action).toContain(encodeURIComponent('/plans?tab=1'));
  });

  it('dismisses when backdrop is clicked', () => {
    const closedSpy = vi.fn();
    component.closed.subscribe(closedSpy);
    component.open = true;
    fixture.detectChanges();
    const dialog = fixture.nativeElement.querySelector('dialog') as HTMLDialogElement;
    dialog.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    expect(closedSpy).toHaveBeenCalled();
  });

  it('emits closed when cancel is clicked', () => {
    const closedSpy = vi.fn();
    component.closed.subscribe(closedSpy);
    component.open = true;
    fixture.detectChanges();
    const cancel = fixture.nativeElement.querySelector(
      '.sign-in-context-modal__cancel'
    ) as HTMLButtonElement;
    cancel.click();
    expect(closedSpy).toHaveBeenCalled();
    expect(HTMLDialogElement.prototype.close).toHaveBeenCalled();
  });

  it('emits closed on Escape keydown on dialog', () => {
    const closedSpy = vi.fn();
    component.closed.subscribe(closedSpy);
    component.open = true;
    fixture.detectChanges();
    const dialog = fixture.nativeElement.querySelector('dialog') as HTMLDialogElement;
    dialog.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(closedSpy).toHaveBeenCalled();
  });

  it('does not show copy success when clipboard write fails', async () => {
    const writeText = vi.fn().mockRejectedValue(new Error('denied'));
    vi.stubGlobal('navigator', { userAgent: 'Line/14.0', clipboard: { writeText } });
    component.open = true;
    fixture.detectChanges();

    await (component as unknown as { copyLoginPageUrl: () => Promise<void> }).copyLoginPageUrl();
    fixture.detectChanges();

    expect(writeText).toHaveBeenCalled();
    expect(fixture.nativeElement.querySelector('.login-in-app-banner__copy-status')).toBeNull();
  });

  it('does not embed javascript scheme in OAuth action when returnToUrl is unsafe', () => {
    component.returnToUrl = 'javascript:alert(1)';
    component.open = true;
    fixture.detectChanges();
    const action = decodeURIComponent(
      fixture.nativeElement.querySelector('form.google-oauth-form')?.getAttribute('action') ?? ''
    );
    expect(action).not.toContain('javascript:');
    expect(action).toContain('_post_login=');
  });

  it('does not dismiss when clicking modal panel content', () => {
    const closedSpy = vi.fn();
    component.closed.subscribe(closedSpy);
    component.open = true;
    fixture.detectChanges();
    const title = fixture.nativeElement.querySelector('.form-dialog__title') as HTMLElement;
    title.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    expect(closedSpy).not.toHaveBeenCalled();
  });

  it('copies window.location.href as fallback when returnToUrl is null', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal('navigator', { userAgent: 'Line/14.0', clipboard: { writeText } });
    component.returnToUrl = null;
    await (component as unknown as { copyLoginPageUrl: () => Promise<void> }).copyLoginPageUrl();
    expect(writeText).toHaveBeenCalledWith(`${origin}/public-plans/results?planId=1`);
  });
});

describe('SignInContextModalComponent in-app browser', () => {
  let fixture: ComponentFixture<SignInContextModalComponent>;

  beforeEach(async () => {
    vi.stubGlobal('window', {
      location: { href: 'http://localhost:4200/login', pathname: '/login', origin },
      navigator: { userAgent: 'Line/14.0' }
    });
    vi.stubGlobal('navigator', { userAgent: 'Line/14.0', clipboard: { writeText: vi.fn() } });
    HTMLDialogElement.prototype.showModal = vi.fn();
    HTMLDialogElement.prototype.close = vi.fn();

    await TestBed.configureTestingModule({
      imports: [
        SignInContextModalComponent,
        TranslateModule.forRoot({
          loader: { provide: TranslateLoader, useClass: DummyLoader }
        })
      ]
    }).compileComponents();

    fixture = TestBed.createComponent(SignInContextModalComponent);
    fixture.componentInstance.open = true;
    fixture.detectChanges();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('shows in-app browser guidance banner for Line WebView', () => {
    expect(fixture.nativeElement.querySelector('.login-in-app-banner')).toBeTruthy();
  });
});