import { Component, EventEmitter, Input, OnDestroy, OnInit, Output, inject } from '@angular/core';
import { NavigationEnd, Router, RouterLink, RouterLinkActive } from '@angular/router';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { filter, Subscription } from 'rxjs';
import { loginReturnQueryForLocation } from '../../../core/auth/login-auth-urls';
import { researchReportPathForAppLang } from '../../../core/app-locale';
import { type CurrentUser } from '../../../services/api.service';
import { NavDropdownComponent } from '../nav-dropdown/nav-dropdown.component';
import { LanguageSwitcherComponent } from '../language-switcher/language-switcher.component';
import { BackendWarmupLoadingComponent } from '../backend-warmup-loading/backend-warmup-loading.component';
import { BACKEND_WARMUP_I18N } from '../../../core/backend-warmup/backend-warmup';
import { emailLocalPart } from '../../../domain/auth/email-local-part';

/** 画面完結のドロップダウンは app-nav-dropdown に委譲。ここは認証・リンク構成だけ。 */
@Component({
  selector: 'app-navbar',
  standalone: true,
  imports: [RouterLink, RouterLinkActive, TranslateModule, NavDropdownComponent, LanguageSwitcherComponent, BackendWarmupLoadingComponent],
  template: `
    <nav class="app-nav" [attr.aria-label]="'nav.main' | translate" [attr.data-menu-open]="isMenuOpen">
      <a class="brand" routerLink="/" routerLinkActive="is-active" [routerLinkActiveOptions]="{ exact: true }">AGRR</a>
      <button
        class="menu-toggle"
        type="button"
        [attr.aria-expanded]="isMenuOpen"
        [attr.aria-label]="isMenuOpen ? ('nav.close_menu' | translate) : ('nav.open_menu' | translate)"
        (click)="toggleMenu()"
      >
        <span class="menu-toggle-icon" aria-hidden="true"></span>
      </button>
      <ul class="nav-links" role="list">
        @if (user) {
          <li><a class="nav-link" routerLink="/plans" [class.is-active]="isPlanNavActive()">{{ 'nav.plan' | translate }}</a></li>
          <li>
            <a
              class="nav-link nav-link--with-badge"
              routerLink="/work"
              [class.is-active]="isWorkLogNavActive()"
              [attr.aria-label]="workLogOverdueCount > 0 ? ('nav.work_log_overdue_aria' | translate: { count: workLogOverdueCount }) : null"
            >
              {{ 'nav.work_log' | translate }}
              @if (workLogOverdueCount > 0) {
                <span class="nav-link__badge" aria-hidden="true">{{ workLogOverdueCount }}</span>
              }
            </a>
          </li>
          <li>
            <app-nav-dropdown
              triggerLabelKey="nav.menu_masters"
              panelId="nav-masters-panel"
              [items]="mastersItems"
              [isOpen]="openDropdownId === 'masters'"
              (opened)="openDropdownId = 'masters'"
              (closed)="openDropdownId = null"
            />
          </li>
        }
        <li><a class="nav-link" routerLink="/public-plans/new" routerLinkActive="is-active">{{ 'nav.new_plan' | translate }}</a></li>
        <li><a class="nav-link" routerLink="/entry-schedule" routerLinkActive="is-active">{{ 'nav.entry_schedule' | translate }}</a></li>
        <li><a class="nav-link" [href]="reportUrl">{{ 'nav.reports' | translate }}</a></li>
        <li>
          <app-nav-dropdown
            triggerLabelKey="nav.menu_more"
            panelId="nav-more-panel"
            [items]="moreItems"
            [isOpen]="openDropdownId === 'more'"
            (opened)="openDropdownId = 'more'"
            (closed)="openDropdownId = null"
          />
        </li>
      </ul>
      <div class="auth">
        <app-language-switcher />
        @if (loading) {
          <span class="status">{{ 'status.checking' | translate }}</span>
        } @else if (databaseWarming) {
          <app-backend-warmup-loading
            [messageKey]="databaseWarmupMessageKey"
            [compact]="true"
          />
          <button class="retry-button" type="button" (click)="retrySession.emit()">
            {{ 'status.retry' | translate }}
          </button>
        } @else if (sessionUnavailable) {
          <span class="status status--unavailable">{{ 'status.session_unavailable' | translate }}</span>
          <button class="retry-button" type="button" (click)="retrySession.emit()">
            {{ 'status.retry' | translate }}
          </button>
        } @else if (user) {
          <span
            class="user-name"
            [attr.title]="userEmailTitle(user)"
            [attr.aria-label]="userAccountAriaLabel(user)"
          >{{ displayUserName(user) }}</span>
          <button class="logout-button" type="button" (click)="logout.emit()">
            {{ 'nav.logout' | translate }}
          </button>
        } @else {
          <a class="login-link login-link--signup" routerLink="/login" [queryParams]="loginReturnQuery">
            <span class="login-link__primary">{{ 'nav.sign_in.primary' | translate }}</span>
            <span class="login-link__divider" aria-hidden="true">/</span>
            <span class="login-link__secondary">{{ 'nav.sign_in.secondary' | translate }}</span>
          </a>
        }
      </div>
    </nav>
  `,
  styleUrls: ['./navbar.component.css'],
})
export class NavbarComponent implements OnInit, OnDestroy {
  private readonly translate = inject(TranslateService);
  private readonly router = inject(Router);
  private routerSubscription?: Subscription;
  private currentPath = '';

  @Input() user: CurrentUser | null = null;
  @Input() loading = false;
  @Input() sessionUnavailable = false;
  @Input() databaseWarming = false;
  @Input() workLogOverdueCount = 0;
  @Output() logout = new EventEmitter<void>();
  @Output() retrySession = new EventEmitter<void>();

  protected readonly databaseWarmupMessageKey = BACKEND_WARMUP_I18N.database;

  /** 画面完結: どれか一つだけ開く（interactor 不要） */
  openDropdownId: 'masters' | 'more' | null = null;

  /** モバイルメニューの開閉状態 */
  isMenuOpen = false;

  toggleMenu(): void {
    this.isMenuOpen = !this.isMenuOpen;
  }

  ngOnInit(): void {
    this.syncCurrentPath();
    this.routerSubscription = this.router.events
      .pipe(filter((event): event is NavigationEnd => event instanceof NavigationEnd))
      .subscribe(() => {
        this.syncCurrentPath();
        this.closeMobileMenu();
      });
  }

  ngOnDestroy(): void {
    this.routerSubscription?.unsubscribe();
  }

  private closeMobileMenu(): void {
    this.isMenuOpen = false;
    this.openDropdownId = null;
  }

  isPlanNavActive(): boolean {
    const path = this.currentPath;
    if (!path.startsWith('/plans')) {
      return false;
    }
    if (path === '/plans' || path === '/plans/new') {
      return true;
    }
    if (/^\/plans\/\d+\/(work|work_records)(\/|$)/.test(path)) {
      return false;
    }
    return /^\/plans\/\d+(\/|$)/.test(path) || path.startsWith('/plans/');
  }

  isWorkLogNavActive(): boolean {
    const path = this.currentPath;
    return path === '/work' || /^\/plans\/\d+\/(work|work_records)(\/|$)/.test(path);
  }

  private syncCurrentPath(): void {
    this.currentPath = this.router.url.split('?')[0] ?? '';
  }

  readonly mastersItems: { link: string; labelKey: string }[] = [
    { link: '/farms', labelKey: 'nav.farms' },
    { link: '/crops', labelKey: 'nav.crops' },
    { link: '/fertilizes', labelKey: 'nav.fertilizes' },
    { link: '/pests', labelKey: 'nav.pests' },
    { link: '/pesticides', labelKey: 'nav.pesticides' },
    { link: '/agricultural_tasks', labelKey: 'nav.agricultural_tasks' },
    { link: '/interaction_rules', labelKey: 'nav.interaction_rules' },
  ];

  private readonly baseMoreItems: { link: string; labelKey: string }[] = [
    { link: '/about', labelKey: 'nav.about' },
    { link: '/contact', labelKey: 'nav.contact' },
    { link: '/privacy', labelKey: 'nav.privacy' },
    { link: '/terms', labelKey: 'nav.terms' },
  ];

  get moreItems(): { link: string; labelKey: string }[] {
    if (!this.user) {
      return this.baseMoreItems;
    }
    return [
      { link: '/account', labelKey: 'nav.account' },
      { link: '/api-keys', labelKey: 'nav.api_keys' },
      ...this.baseMoreItems
    ];
  }

  /** ログイン後に戻る URL（ログインページ自身では付けない）。 */
  get loginReturnQuery(): { return_to?: string } {
    if (typeof window === 'undefined') {
      return {};
    }
    return loginReturnQueryForLocation({
      href: window.location.href || `${window.location.origin}/`,
      pathname: window.location.pathname ?? '',
      origin: window.location.origin
    });
  }

  get reportUrl(): string {
    const origin = typeof window !== 'undefined' ? window.location.origin : '';
    const lang = this.translate.currentLang || this.translate.defaultLang || 'ja';
    const reportPath = researchReportPathForAppLang(lang);
    return `${origin}${reportPath}`;
  }

  /** Dev mock users keep locale-aware short label; otherwise email local part or i18n fallback. */
  displayUserName(user: CurrentUser): string {
    const mapped = this.devMockDisplayName(user.email);
    if (mapped) return mapped;
    const local = emailLocalPart(user.email);
    if (local) return local;
    return this.translate.instant('nav.user_fallback');
  }

  userEmailTitle(user: CurrentUser): string | null {
    const trimmed = user.email?.trim();
    if (!trimmed || emailLocalPart(user.email) === null) return null;
    return trimmed;
  }

  userAccountAriaLabel(user: CurrentUser): string | null {
    const trimmed = user.email?.trim();
    if (!trimmed || emailLocalPart(user.email) === null) return null;
    return this.translate.instant('nav.user_account_aria', { email: trimmed });
  }

  private devMockDisplayName(email: string | null | undefined): string | null {
    const keyByEmail: Record<string, string> = {
      'developer@agrr.dev': 'auth.login.dev_login_as_developer',
      'farmer@agrr.dev': 'auth.login.dev_login_as_farmer',
      'researcher@agrr.dev': 'auth.login.dev_login_as_researcher',
    };
    const key = email ? keyByEmail[email.toLowerCase()] : undefined;
    if (!key) return null;

    const full = this.translate.instant(key);
    const lang = this.translate.currentLang || this.translate.defaultLang || 'ja';
    if (lang === 'ja') return full.replace(/でログイン$/, '');
    if (lang === 'en') return full.replace(/^Login as /i, '');
    if (lang === 'in') return full.replace(/ के रूप में लॉगिन$/, '');
    return full;
  }
}
