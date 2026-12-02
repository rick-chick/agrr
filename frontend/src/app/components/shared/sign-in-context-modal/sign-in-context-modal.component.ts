import {
  AfterViewInit,
  Component,
  ElementRef,
  EventEmitter,
  Input,
  OnChanges,
  Output,
  SimpleChanges,
  ViewChild,
  signal
} from '@angular/core';
import { TranslateModule } from '@ngx-translate/core';
import { environment } from '../../../../environments/environment';
import { getApiBaseUrl } from '../../../core/api-base-url';
import { detectInAppBrowser } from '../../../core/auth/in-app-browser';
import {
  DEV_MOCK_LOGIN_USERS,
  buildGoogleOAuthStartUrl,
  buildMockLoginUrl,
  oauthLocationForLogin,
  type DevMockLoginUser
} from '../../../core/auth/login-auth-urls';

const DEV_MOCK_LOGIN_I18N: Record<DevMockLoginUser, string> = {
  developer: 'auth.login.dev_login_as_developer',
  farmer: 'auth.login.dev_login_as_farmer',
  researcher: 'auth.login.dev_login_as_researcher'
};

@Component({
  selector: 'app-sign-in-context-modal',
  standalone: true,
  imports: [TranslateModule],
  template: `
    <dialog
      #dialogRef
      class="form-dialog sign-in-context-modal"
      role="dialog"
      aria-modal="true"
      [attr.aria-labelledby]="dialogTitleId"
      (keydown)="onDialogKeydown($event)"
      (click)="onBackdropClick($event)"
      (cancel)="onNativeCancel($event)"
    >
      <h2 [id]="dialogTitleId" class="form-dialog__title">
        {{ dialogTitle | translate }}
      </h2>
      @if (contextTitle) {
        <p class="sign-in-context-modal__context-title">{{ contextTitle }}</p>
      }
      @if (contextDescription) {
        <p class="sign-in-context-modal__lead">{{ contextDescription }}</p>
      }
      @if (showAutoSaveNotice) {
        <aside class="sign-in-context-modal__auto-save" role="status">
          <p>{{ 'auth.login.auto_save_banner' | translate }}</p>
        </aside>
      }
      @if (showInAppBrowserBanner) {
        <aside class="login-in-app-banner" role="status">
          <p class="login-in-app-banner__title">{{ 'auth.login.in_app_browser.title' | translate }}</p>
          <p class="login-in-app-banner__body">{{ 'auth.login.in_app_browser.body' | translate }}</p>
          <button type="button" class="btn btn-secondary" (click)="copyLoginPageUrl()">
            {{ 'auth.login.in_app_browser.copy_url' | translate }}
          </button>
          @if (urlCopied()) {
            <p class="login-in-app-banner__copy-status" aria-live="polite">
              {{ 'auth.login.in_app_browser.copy_success' | translate }}
            </p>
          }
        </aside>
      }
      <form class="google-oauth-form" method="post" [action]="googleOAuthStartUrl">
        <button type="submit" class="login-button login-button--google">
          <svg class="login-button__google-icon" viewBox="0 0 48 48" aria-hidden="true" focusable="false">
            <path
              fill="#EA4335"
              d="M24 9.5c3.54 0 6.71 1.22 9.21 3.6l6.85-6.85C35.9 2.38 30.47 0 24 0 14.62 0 6.51 5.38 2.56 13.22l7.98 6.19C12.43 13.72 17.74 9.5 24 9.5z"
            />
            <path
              fill="#4285F4"
              d="M46.98 24.55c0-1.57-.15-3.09-.38-4.55H24v9.02h12.94c-.56 2.94-2.23 5.43-4.76 7.07l7.73 6c4.51-4.18 7.09-10.36 7.09-17.54z"
            />
            <path
              fill="#FBBC05"
              d="M10.53 28.59c-.48-1.45-.76-2.99-.76-4.59s.27-3.14.76-4.59l-7.98-6.19C.92 16.46 0 20.12 0 24c0 3.88.92 7.54 2.56 10.78l7.97-6.19z"
            />
            <path
              fill="#34A853"
              d="M24 48c6.48 0 11.93-2.13 15.89-5.81l-7.73-6c-2.15 1.45-4.92 2.3-8.16 2.3-6.26 0-11.57-4.22-13.47-9.91l-7.98 6.19C6.51 42.62 14.62 48 24 48z"
            />
          </svg>
          <span class="login-button__label">{{ 'auth.login.google_button' | translate }}</span>
        </button>
      </form>
      <ul class="sign-in-context-modal__reassurance" role="list">
        <li>{{ 'auth.login.reassurance.free' | translate }}</li>
        <li>{{ 'auth.login.reassurance.quick_signin' | translate }}</li>
        <li>{{ 'auth.login.reassurance.google_scopes' | translate }}</li>
      </ul>
      @if (showDevMockLogin) {
        <div class="sign-in-context-modal__dev">
          <h3 class="sign-in-context-modal__dev-title">{{ 'auth.login.dev_login_title' | translate }}</h3>
          <div class="sign-in-context-modal__dev-links">
            @for (user of devMockLoginUsers; track user) {
              <a class="btn btn-secondary" [href]="mockLoginUrl(user)">
                {{ devMockLoginLabelKey(user) | translate }}
              </a>
            }
          </div>
          <p class="sign-in-context-modal__dev-note">{{ 'auth.login.dev_login_note' | translate }}</p>
        </div>
      }
      <div class="form-card__actions">
        <button
          type="button"
          class="btn btn-secondary sign-in-context-modal__cancel"
          (click)="dismiss()"
        >
          {{ 'shared.sign_in_context_modal.cancel' | translate }}
        </button>
      </div>
    </dialog>
  `,
  styleUrls: ['./sign-in-context-modal.component.css', '../form-dialog-shared.css']
})
export class SignInContextModalComponent implements OnChanges, AfterViewInit {
  private readonly apiBase = getApiBaseUrl();

  protected readonly dialogTitleId = 'sign-in-context-modal-title';
  protected readonly showDevMockLogin = environment.enableDevMockLogin;
  protected readonly devMockLoginUsers = DEV_MOCK_LOGIN_USERS;
  protected readonly showInAppBrowserBanner =
    typeof navigator !== 'undefined' && detectInAppBrowser(navigator.userAgent) !== null;
  protected readonly urlCopied = signal(false);

  @ViewChild('dialogRef') private dialogRef?: ElementRef<HTMLDialogElement>;

  @Input() open = false;
  @Input() contextTitle: string | null = null;
  @Input() contextDescription: string | null = null;
  @Input() returnToUrl: string | null = null;
  @Input() showAutoSaveNotice = false;

  @Output() readonly closed = new EventEmitter<void>();

  protected get dialogTitle(): string {
    return 'shared.sign_in_context_modal.default_title';
  }

  protected get googleOAuthStartUrl(): string {
    const location = this.resolveOauthLocation();
    return buildGoogleOAuthStartUrl(this.apiBase, location);
  }

  ngAfterViewInit(): void {
    this.syncDialogOpenState();
  }

  ngOnChanges(changes: SimpleChanges): void {
    if (changes['open']) {
      this.syncDialogOpenState();
    }
  }

  onDialogKeydown(event: KeyboardEvent): void {
    if (event.key === 'Escape') {
      event.preventDefault();
      this.dismiss();
      return;
    }
    if (event.key !== 'Tab') {
      return;
    }
    const dialog = this.dialogRef?.nativeElement;
    if (!dialog) {
      return;
    }
    const focusables = this.getFocusableElements(dialog);
    if (focusables.length === 0) {
      return;
    }
    const first = focusables[0];
    const last = focusables[focusables.length - 1];
    const active = document.activeElement;
    if (event.shiftKey && active === first) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && active === last) {
      event.preventDefault();
      first.focus();
    }
  }

  onBackdropClick(event: MouseEvent): void {
    if (event.target === this.dialogRef?.nativeElement) {
      this.dismiss();
    }
  }

  onNativeCancel(event: Event): void {
    event.preventDefault();
    this.dismiss();
  }

  dismiss(): void {
    const dialog = this.dialogRef?.nativeElement;
    if (dialog) {
      if (typeof dialog.close === 'function') {
        dialog.close();
      } else {
        dialog.removeAttribute('open');
      }
    }
    this.closed.emit();
  }

  protected mockLoginUrl(user: DevMockLoginUser): string {
    return buildMockLoginUrl(this.apiBase, user, this.resolveOauthLocation());
  }

  protected devMockLoginLabelKey(user: DevMockLoginUser): string {
    return DEV_MOCK_LOGIN_I18N[user];
  }

  protected async copyLoginPageUrl(): Promise<void> {
    if (typeof window === 'undefined') {
      return;
    }
    const targetUrl = this.returnToUrl || window.location.href;
    if (!targetUrl) {
      return;
    }
    try {
      await navigator.clipboard?.writeText(targetUrl);
      this.urlCopied.set(true);
    } catch {
      this.urlCopied.set(false);
    }
  }

  private resolveOauthLocation() {
    const href =
      this.returnToUrl ??
      (typeof window !== 'undefined'
        ? window.location.href
        : 'http://localhost:4200/');
    const origin =
      typeof window !== 'undefined' ? window.location.origin : 'http://localhost:4200';
    let pathname = '/';
    try {
      pathname = new URL(href).pathname;
    } catch {
      pathname = typeof window !== 'undefined' ? window.location.pathname : '/';
    }
    return oauthLocationForLogin({ href, pathname, origin }, href);
  }

  private syncDialogOpenState(): void {
    const dialog = this.dialogRef?.nativeElement;
    if (!dialog) {
      return;
    }
    if (this.open) {
      if (!dialog.open) {
        if (typeof dialog.showModal === 'function') {
          dialog.showModal();
        } else {
          dialog.setAttribute('open', '');
        }
      }
    } else if (dialog.open) {
      if (typeof dialog.close === 'function') {
        dialog.close();
      } else {
        dialog.removeAttribute('open');
      }
    }
  }

  private getFocusableElements(root: HTMLElement): HTMLElement[] {
    return Array.from(
      root.querySelectorAll<HTMLElement>(
        'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
      )
    );
  }
}