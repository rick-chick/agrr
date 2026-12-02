import { Component, inject, OnDestroy, OnInit, signal } from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { TranslateModule } from '@ngx-translate/core';
import { take } from 'rxjs';
import { environment } from '../../../../environments/environment';
import { getApiBaseUrl } from '../../../core/api-base-url';
import { detectInAppBrowser } from '../../../core/auth/in-app-browser';
import { AppSeoMetaService } from '../../../core/seo/app-seo-meta.service';
import { AuthService } from '../../../services/auth.service';
import {
  buildGoogleOAuthStartUrl,
  buildMockLoginUrl,
  DEFAULT_POST_LOGIN_PATH,
  DEV_MOCK_LOGIN_USERS,
  loginErrorMessageKey,
  navigateTargetFromReturnTo,
  oauthLocationForLogin,
  shouldShowPublicPlanAutoSaveBanner,
  type DevMockLoginUser
} from '../../../core/auth/login-auth-urls';
import { peekPendingPublicPlanSave } from '../../../services/public-plans/pending-public-plan-save';

const DEV_MOCK_LOGIN_I18N: Record<DevMockLoginUser, string> = {
  developer: 'auth.login.dev_login_as_developer',
  farmer: 'auth.login.dev_login_as_farmer',
  researcher: 'auth.login.dev_login_as_researcher'
};

const DEV_MOCK_LOGIN_CSS: Record<DevMockLoginUser, string> = {
  developer: 'mock-btn-developer',
  farmer: 'mock-btn-farmer',
  researcher: 'mock-btn-researcher'
};

@Component({
  selector: 'app-login',
  standalone: true,
  imports: [TranslateModule],
  template: `
    <section class="login">
      <h1>{{ 'auth.login.title' | translate }}</h1>
      <p class="login-subtitle">{{ 'auth.login.subtitle' | translate }}</p>
      @if (showAutoSaveBanner) {
        <aside class="login-context-banner" role="status">
          <p>{{ 'auth.login.auto_save_banner' | translate }}</p>
        </aside>
      }
      @if (loginErrorMessageKey) {
        <div class="login-error-banner" role="alert">
          <p>{{ loginErrorMessageKey | translate }}</p>
        </div>
      }
      @if (showInAppBrowserBanner) {
        <aside class="login-in-app-banner" role="status">
          <p class="login-in-app-banner__title">{{ 'auth.login.in_app_browser.title' | translate }}</p>
          <p class="login-in-app-banner__body">{{ 'auth.login.in_app_browser.body' | translate }}</p>
          <button type="button" class="btn btn-secondary login-in-app-banner__copy" (click)="copyLoginPageUrl()">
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
      <ul class="login-reassurance" role="list">
        <li>{{ 'auth.login.reassurance.free' | translate }}</li>
        <li>{{ 'auth.login.reassurance.quick_signin' | translate }}</li>
        <li>{{ 'auth.login.reassurance.google_scopes' | translate }}</li>
      </ul>
      <section class="login-benefits" aria-labelledby="login-benefits-heading">
        <h2 id="login-benefits-heading" class="login-benefits__title">
          {{ 'auth.login.benefits.title' | translate }}
        </h2>
        <ul class="login-benefits__list" role="list">
          <li>{{ 'auth.login.benefits.save' | translate }}</li>
          <li>{{ 'auth.login.benefits.work' | translate }}</li>
          <li>{{ 'auth.login.benefits.reschedule' | translate }}</li>
        </ul>
      </section>

      @if (showDevMockLogin) {
        <div class="dev-login-section">
          <h2 class="dev-login-title">{{ 'auth.login.dev_login_title' | translate }}</h2>
          <div class="dev-login-buttons">
            @for (user of devMockLoginUsers; track user) {
              <a [class]="'mock-btn ' + mockLoginBtnClass(user)" [href]="mockLoginUrl(user)">
                {{ devMockLoginLabelKey(user) | translate }}
              </a>
            }
          </div>
          <p class="dev-note">{{ 'auth.login.dev_login_note' | translate }}</p>
        </div>
      }
    </section>
  `,
  styleUrls: ['./login.component.css']
})
export class LoginComponent implements OnInit, OnDestroy {
  private readonly authService = inject(AuthService);
  private readonly router = inject(Router);
  private readonly route = inject(ActivatedRoute);
  private readonly seoMeta = inject(AppSeoMetaService);

  protected readonly showDevMockLogin = environment.enableDevMockLogin;
  protected readonly devMockLoginUsers = DEV_MOCK_LOGIN_USERS;
  protected readonly showInAppBrowserBanner =
    typeof navigator !== 'undefined' && detectInAppBrowser(navigator.userAgent) !== null;
  protected readonly urlCopied = signal(false);
  /** `googleOAuthStartUrl` より先に初期化すること（OAuth return_to 算出に必要） */
  protected readonly oauthLocation = this.resolveOauthLocation();
  protected readonly googleOAuthStartUrl = this.buildGoogleOAuthStartUrl();
  protected readonly loginErrorMessageKey = loginErrorMessageKey(
    this.route.snapshot.queryParamMap.get('error')
  );
  protected readonly showAutoSaveBanner = shouldShowPublicPlanAutoSaveBanner(
    this.route.snapshot.queryParamMap.get('return_to'),
    typeof window !== 'undefined' && peekPendingPublicPlanSave() !== null
  );

  ngOnInit(): void {
    this.seoMeta.applyNoIndexMeta();

    this.authService
      .loadCurrentUser()
      .pipe(take(1))
      .subscribe((user) => {
        if (user) {
          const target = navigateTargetFromReturnTo(
            this.route.snapshot.queryParamMap.get('return_to'),
            window.location.origin
          );
          void this.router.navigateByUrl(target ?? DEFAULT_POST_LOGIN_PATH, { replaceUrl: true });
        }
      });
  }

  ngOnDestroy(): void {
    this.seoMeta.removeNoIndexMeta();
  }

  protected async copyLoginPageUrl(): Promise<void> {
    if (typeof window === 'undefined') {
      return;
    }
    const href = window.location.href;
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(href);
      } else {
        return;
      }
      this.urlCopied.set(true);
    } catch {
      this.urlCopied.set(false);
    }
  }

  protected mockLoginUrl(user: DevMockLoginUser): string {
    return buildMockLoginUrl(getApiBaseUrl(), user, this.oauthLocation);
  }

  protected devMockLoginLabelKey(user: DevMockLoginUser): string {
    return DEV_MOCK_LOGIN_I18N[user];
  }

  protected mockLoginBtnClass(user: DevMockLoginUser): string {
    return DEV_MOCK_LOGIN_CSS[user];
  }

  private resolveOauthLocation() {
    const returnTo = this.route.snapshot.queryParamMap.get('return_to');
    return oauthLocationForLogin(window.location, returnTo);
  }

  private buildGoogleOAuthStartUrl(): string {
    return buildGoogleOAuthStartUrl(getApiBaseUrl(), this.oauthLocation);
  }
}