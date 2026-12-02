import { isPlatformBrowser } from '@angular/common';
import { Component, OnDestroy, OnInit, inject, PLATFORM_ID } from '@angular/core';
import { HttpClient } from '@angular/common/http';
import { Router, RouterOutlet, NavigationEnd } from '@angular/router';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { filter, Subscription, take } from 'rxjs';
import { getGoogleAdsLoginConversionSendTo } from './core/google-ads-runtime-config';
import { AppSeoMetaService } from './core/seo/app-seo-meta.service';
import { NavbarComponent } from './components/shared/navbar/navbar.component';
import { FooterComponent } from './components/shared/footer/footer.component';
import { FlashMessageComponent } from './components/shared/flash-message/flash-message.component';
import { UndoToastComponent } from './components/shared/undo-toast/undo-toast.component';
import { CookieConsentBannerComponent } from './components/shared/cookie-consent-banner/cookie-consent-banner.component';
import { I18nBootstrapErrorBannerComponent } from './components/shared/i18n-bootstrap-error-banner/i18n-bootstrap-error-banner.component';
import { OfflineBannerComponent } from './components/shared/offline-banner/offline-banner.component';
import { GoogleAnalyticsService } from './services/google-analytics.service';
import { POST_LOGIN_QUERY_PARAM } from './core/auth/login-auth-urls';
import { AuthService } from './services/auth.service';
import { UndoToastService } from './services/undo-toast.service';
import { LoadNavOverdueBadgeUseCase } from './usecase/nav/load-nav-overdue-badge.usecase';
import {
  NAV_OVERDUE_BADGE_PROVIDERS,
  NavOverdueBadgePresenter
} from './usecase/nav/nav-overdue-badge.providers';
import { AppFatalErrorService } from './core/errors/app-fatal-error.service';
import { getApiBaseUrl } from './core/api-base-url';
import { pingDaemonWakeup } from './core/daemon-warmup/ping-daemon-wakeup';
import { ErrorFallbackComponent } from './components/shared/error-fallback/error-fallback.component';
import { FlashMessageService } from './services/flash-message.service';
import { peekPendingPublicPlanSave } from './services/public-plans/pending-public-plan-save';

@Component({
  selector: 'app-root',
  standalone: true,
  imports: [
    RouterOutlet,
    TranslateModule,
    NavbarComponent,
    FooterComponent,
    FlashMessageComponent,
    UndoToastComponent,
    CookieConsentBannerComponent,
    ErrorFallbackComponent,
    I18nBootstrapErrorBannerComponent,
    OfflineBannerComponent
  ],
  providers: [...NAV_OVERDUE_BADGE_PROVIDERS],
  templateUrl: './app.html',
  styleUrls: ['./app.css']
})
export class App implements OnInit, OnDestroy {
  private readonly translate = inject(TranslateService);
  private readonly seoMeta = inject(AppSeoMetaService);
  protected readonly authService = inject(AuthService);
  private readonly router = inject(Router);
  private readonly undoToastService = inject(UndoToastService);
  private readonly googleAnalytics = inject(GoogleAnalyticsService);
  private readonly navOverdueBadgePresenter = inject(NavOverdueBadgePresenter);
  private readonly loadNavOverdueBadgeUseCase = inject(LoadNavOverdueBadgeUseCase);
  private readonly fatalErrorService = inject(AppFatalErrorService);
  private readonly http = inject(HttpClient);
  private readonly platformId = inject(PLATFORM_ID);
  private readonly flashMessage = inject(FlashMessageService);
  private routerSubscription?: Subscription;
  private langChangeSubscription?: Subscription;

  readonly workLogOverdueCount = this.navOverdueBadgePresenter.overdueCount;
  readonly hasFatalError = this.fatalErrorService.hasFatalError;

  performUndo(): void {
    this.undoToastService.performUndo();
  }

  logout(): void {
    this.authService.logout().subscribe({
      next: () => {
        this.navOverdueBadgePresenter.reset();
        this.router.navigate(['/login']);
      },
      error: () => {
        this.navOverdueBadgePresenter.reset();
        this.router.navigate(['/login']);
      }
    });
  }

  retrySession(): void {
    this.authService.retryLoadCurrentUser().pipe(take(1)).subscribe(() => {
      this.refreshNavOverdueBadge();
    });
  }

  ngOnInit(): void {
    this.seoMeta.refreshDefaultMeta();

    this.langChangeSubscription = this.translate.onLangChange.subscribe(() => {
      this.seoMeta.refreshDefaultMeta();
    });

    this.googleAnalytics.applyStoredConsent();

    if (isPlatformBrowser(this.platformId)) {
      pingDaemonWakeup(this.http, getApiBaseUrl());
    }

    this.authService
      .loadCurrentUser()
      .pipe(take(1))
      .subscribe(() => {
        void this.handleOAuthLandingSideEffects();
        this.refreshNavOverdueBadge();
      });

    this.routerSubscription = this.router.events
      .pipe(filter((event): event is NavigationEnd => event instanceof NavigationEnd))
      .subscribe((event) => {
        this.googleAnalytics.trackPageView(event.urlAfterRedirects);
        this.seoMeta.refreshDefaultMeta();
        this.refreshNavOverdueBadge();
      });
  }

  ngOnDestroy(): void {
    this.routerSubscription?.unsubscribe();
    this.langChangeSubscription?.unsubscribe();
  }

  private async handleOAuthLandingSideEffects(): Promise<void> {
    await this.consumeOAuthLandingQuery();
  }

  private refreshNavOverdueBadge(): void {
    if (!this.authService.user()) {
      this.navOverdueBadgePresenter.reset();
      return;
    }
    this.loadNavOverdueBadgeUseCase.execute();
  }

  /**
   * OAuth 着地クエリ（`_agrr_oauth`・`_post_login`）を 1 回の遷移で消費する。
   */
  private async consumeOAuthLandingQuery(): Promise<void> {
    const tree = this.router.parseUrl(this.router.url);
    const hadOAuthConversion = tree.queryParams['_agrr_oauth'] === '1';
    const postLogin = tree.queryParams[POST_LOGIN_QUERY_PARAM];
    if (!hadOAuthConversion && (typeof postLogin !== 'string' || !postLogin)) {
      return;
    }

    if (hadOAuthConversion) {
      const sendTo = getGoogleAdsLoginConversionSendTo();
      if (this.authService.user() && sendTo) {
        this.googleAnalytics.trackAdsConversion({ send_to: sendTo });
      }
      if (this.authService.user() && peekPendingPublicPlanSave() === null) {
        this.flashMessage.show({
          type: 'success',
          text: 'auth.flash.login_success'
        });
      }
      delete tree.queryParams['_agrr_oauth'];
    }

    if (typeof postLogin === 'string' && postLogin && this.authService.user()) {
      delete tree.queryParams[POST_LOGIN_QUERY_PARAM];
      const target = this.router.parseUrl(postLogin.startsWith('/') ? postLogin : `/${postLogin}`);
      await this.router.navigateByUrl(target, { replaceUrl: true });
      return;
    }

    if (hadOAuthConversion) {
      await this.router.navigateByUrl(tree, { replaceUrl: true });
    }
  }
}
