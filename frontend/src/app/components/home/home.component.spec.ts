import { Component, Input, signal } from '@angular/core';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { AuthService } from '../../services/auth.service';
import { HomeComponent } from './home.component';
import { LOAD_HOME_DEMO_GANTT_SHELL } from './home-demo-gantt-shell.loader';

@Component({
  selector: 'app-plan-gantt-climate-shell',
  standalone: true,
  template: ''
})
class StubPlanGanttClimateShellComponent {
  @Input() data: unknown;
  @Input() planType: 'private' | 'public' | 'demo' = 'demo';
}

const homeAccountTranslations = {
  home: {
    index: {
      hero: {
        title: 'Hero',
        subtitle_html: 'Subtitle',
        cta_scroll_demo: 'Try demo',
        cta_entry_schedule: 'View sowing guide',
        cta_footer_link: 'Create plan'
      },
      account: {
        title: 'Free account benefits',
        lead: 'Save plans and keep working.',
        cta: 'Start for free',
        cta_logged_in: 'Go to my plans',
        benefits: {
          farms: { title: 'Farms', description: 'Manage farms' },
          work: { title: 'Work log', description: 'Track tasks' },
          reschedule: { title: 'Reschedule', description: 'Weather-aware moves' }
        }
      }
    }
  }
} as const;

describe('HomeComponent', () => {
  let fixture: ComponentFixture<HomeComponent>;
  let translate: TranslateService;
  let mockAuthUser: ReturnType<typeof signal<unknown>>;

  beforeEach(async () => {
    mockAuthUser = signal(null);
    await TestBed.configureTestingModule({
      imports: [HomeComponent, TranslateModule.forRoot()],
      providers: [
        provideRouter([]),
        {
          provide: LOAD_HOME_DEMO_GANTT_SHELL,
          useValue: () => Promise.resolve(StubPlanGanttClimateShellComponent)
        },
        {
          provide: AuthService,
          useValue: {
            user: vi.fn(() => mockAuthUser())
          }
        }
      ]
    }).compileComponents();

    fixture = TestBed.createComponent(HomeComponent);
    translate = TestBed.inject(TranslateService);
    translate.setTranslation('en', homeAccountTranslations);
    translate.setDefaultLang('en');
    translate.use('en');
  });

  it('shows secondary CTA linking to entry schedule', () => {
    fixture.detectChanges();
    const link = fixture.nativeElement.querySelector(
      'a.hero-entry-schedule-link'
    ) as HTMLAnchorElement;
    expect(link).toBeTruthy();
    expect(link.getAttribute('href')).toBe('/entry-schedule');
    expect(link.textContent?.trim()).toBe('View sowing guide');
  });

  it('shows account section with login CTA when logged out', () => {
    mockAuthUser.set(null);
    fixture.detectChanges();

    const section = fixture.nativeElement.querySelector('.account-section');
    expect(section).toBeTruthy();
    expect(section.querySelector('#home-account-heading')?.textContent?.trim()).toBe(
      'Free account benefits'
    );
    expect(section.querySelectorAll('.feature-card').length).toBe(3);

    const cta = section.querySelector('a.account-section__cta') as HTMLAnchorElement;
    expect(cta).toBeTruthy();
    expect(cta.classList.contains('btn')).toBe(true);
    expect(cta.classList.contains('btn-primary')).toBe(true);
    expect(cta.getAttribute('href')).toBe('/login');
    expect(cta.textContent?.trim()).toBe('Start for free');
  });

  it('shows plans CTA in account section when logged in', () => {
    mockAuthUser.set({
      id: 1,
      name: 'User',
      email: 'user@example.com',
      avatar_url: null,
      admin: false
    });
    fixture.detectChanges();

    const cta = fixture.nativeElement.querySelector(
      'a.account-section__cta'
    ) as HTMLAnchorElement;
    expect(cta.getAttribute('href')).toBe('/plans');
    expect(cta.textContent?.trim()).toBe('Go to my plans');
  });
});
