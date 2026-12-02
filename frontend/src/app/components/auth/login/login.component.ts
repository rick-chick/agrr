import { Component, inject, OnDestroy, OnInit } from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { TranslateModule } from '@ngx-translate/core';
import { take } from 'rxjs';
import { environment } from '../../../../environments/environment';
import { getApiBaseUrl } from '../../../core/api-base-url';
import { AppSeoMetaService } from '../../../core/seo/app-seo-meta.service';
import { AuthService } from '../../../services/auth.service';
import {
  buildGoogleOAuthStartUrl,
  buildMockLoginUrl,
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
      <form class="google-oauth-form" method="post" [action]="googleOAuthStartUrl">
        <button type="submit" class="login-button">
          {{ 'auth.login.google_button' | translate }}
        </button>
      </form>
      <ul class="login-reassurance" role="list">
        <li>{{ 'auth.login.reassurance.free' | translate }}</li>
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
          void this.router.navigateByUrl(target ?? '/', { replaceUrl: true });
        }
      });
  }

  ngOnDestroy(): void {
    this.seoMeta.removeNoIndexMeta();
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
