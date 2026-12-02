import { ComponentFixture, TestBed } from '@angular/core/testing';
import { PLATFORM_ID } from '@angular/core';
import { ActivatedRoute, provideRouter, Router } from '@angular/router';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { of } from 'rxjs';
import { vi } from 'vitest';
import { By } from '@angular/platform-browser';
import { EntryScheduleDetailComponent } from './entry-schedule-detail.component';
import { SignInContextModalHostComponent } from '../shared/sign-in-context-modal/sign-in-context-modal-host.component';
import { ENTRY_SCHEDULE_GATEWAY } from '../../usecase/entry-schedule/entry-schedule-gateway';
import { LoadEntryScheduleCropUseCase } from '../../usecase/entry-schedule/load-entry-schedule-crop.usecase';
import { EntryScheduleDetailPresenter } from '../../adapters/entry-schedule/entry-schedule-detail.presenter';
import { LOAD_ENTRY_SCHEDULE_CROP_OUTPUT_PORT } from '../../usecase/entry-schedule/load-entry-schedule-crop.output-port';
import { PublicPlanStore } from '../../services/public-plans/public-plan-store.service';
import { AuthService } from '../../services/auth.service';
import type { CurrentUser } from '../../services/api.service';
import { BACKEND_WARMUP_I18N } from '../../core/backend-warmup/backend-warmup';

describe('EntryScheduleDetailComponent', () => {
  let fixture: ComponentFixture<EntryScheduleDetailComponent>;
  let translate: TranslateService;
  let authUser: CurrentUser | null = null;
  let getEntryScheduleCrop: ReturnType<typeof vi.fn>;

  beforeEach(async () => {
    authUser = null;
    getEntryScheduleCrop = vi.fn(() =>
      of({
        crop: {
          name: 'Tomato',
          entry_disclaimer: 'Disclaimer',
          reason_summary: 'Summary',
          labels: { sowing: 'Sow', transplanting: 'Transplant' },
          sowing_windows: [],
          transplant_windows: [],
          crop_stages: []
        },
        prediction: {}
      })
    );

    await TestBed.configureTestingModule({
      imports: [EntryScheduleDetailComponent, TranslateModule.forRoot()],
      providers: [
        provideRouter([]),
        {
          provide: AuthService,
          useValue: {
            user: () => authUser
          }
        },
        {
          provide: ActivatedRoute,
          useValue: {
            snapshot: {
              paramMap: { get: vi.fn().mockReturnValue('7') },
              queryParamMap: { get: vi.fn().mockReturnValue('3') }
            },
            paramMap: of({ get: () => '7' }),
            queryParamMap: of({ get: () => '3' })
          }
        },
      ]
    })
      .overrideComponent(EntryScheduleDetailComponent, {
        set: {
          providers: [
            LoadEntryScheduleCropUseCase,
            EntryScheduleDetailPresenter,
            { provide: LOAD_ENTRY_SCHEDULE_CROP_OUTPUT_PORT, useExisting: EntryScheduleDetailPresenter },
            {
              provide: ENTRY_SCHEDULE_GATEWAY,
              useValue: {
                getEntryScheduleFarms: vi.fn(),
                getEntryScheduleCrops: vi.fn(),
                getEntryScheduleCrop,
              },
            },
          ],
        },
      })
      .compileComponents();

    fixture = TestBed.createComponent(EntryScheduleDetailComponent);
    translate = TestBed.inject(TranslateService);
    translate.setTranslation('en', {
      'entrySchedule.title': 'Entry schedule',
      'entrySchedule.detailTitle': 'Crop schedule'
    });
    translate.setDefaultLang('en');
    translate.use('en');
  });

  it('renders a visible level-one heading for page title', async () => {
    fixture.detectChanges();
    await fixture.whenStable();
    fixture.detectChanges();

    const heading = fixture.nativeElement.querySelector(
      'h1.compact-header-title .title-text',
    ) as HTMLElement;
    expect(heading).toBeTruthy();
    expect(heading.textContent?.trim()).toBe('Crop schedule');
  });

  it('renders level-one heading during server prerender snapshot', async () => {
    await TestBed.resetTestingModule();
    await TestBed.configureTestingModule({
      imports: [EntryScheduleDetailComponent, TranslateModule.forRoot()],
      providers: [
        provideRouter([]),
        { provide: PLATFORM_ID, useValue: 'server' },
        {
          provide: AuthService,
          useValue: { user: () => null },
        },
        {
          provide: ActivatedRoute,
          useValue: {
            snapshot: {
              paramMap: { get: vi.fn().mockReturnValue('1') },
              queryParamMap: { get: vi.fn().mockReturnValue(null) },
            },
            paramMap: of({ get: () => '1' }),
            queryParamMap: of({ get: () => null }),
          },
        },
      ],
    })
      .overrideComponent(EntryScheduleDetailComponent, {
        set: {
          providers: [
            LoadEntryScheduleCropUseCase,
            EntryScheduleDetailPresenter,
            { provide: LOAD_ENTRY_SCHEDULE_CROP_OUTPUT_PORT, useExisting: EntryScheduleDetailPresenter },
            {
              provide: ENTRY_SCHEDULE_GATEWAY,
              useValue: {
                getEntryScheduleFarms: vi.fn(),
                getEntryScheduleCrops: vi.fn(),
                getEntryScheduleCrop: vi.fn(),
              },
            },
          ],
        },
      })
      .compileComponents();

    const prerenderFixture = TestBed.createComponent(EntryScheduleDetailComponent);
    const prerenderTranslate = TestBed.inject(TranslateService);
    prerenderTranslate.setTranslation('ja', {
      'entrySchedule.detailTitle': '作物別の作付け時期',
      'entrySchedule.title': '作付け時期の目安',
    });
    prerenderTranslate.setDefaultLang('ja');
    prerenderTranslate.use('ja');
    prerenderFixture.detectChanges();
    await prerenderFixture.whenStable();
    prerenderFixture.detectChanges();

    const heading = prerenderFixture.nativeElement.querySelector(
      'h1.compact-header-title .title-text',
    ) as HTMLElement;
    expect(heading?.textContent?.trim()).toBe('作物別の作付け時期');
    expect(getEntryScheduleCrop).not.toHaveBeenCalled();
  });

  it('renders crop content inside a content card for section-hub layout', async () => {
    fixture.detectChanges();
    await fixture.whenStable();
    fixture.detectChanges();

    const contentCard = fixture.nativeElement.querySelector('section.content-card');
    expect(contentCard).toBeTruthy();
    expect(contentCard.querySelector('.disclaimer-banner')).toBeTruthy();
    expect(contentCard.querySelector('#crop-name-heading')).toBeTruthy();
  });

  it('formats unix prediction generated_at as a readable datetime chip', async () => {
    getEntryScheduleCrop.mockReturnValue(
      of({
        farm: { id: 3, name: 'Farm A', latitude: 35, longitude: 139, region: 'jp' },
        crop: {
          id: 7,
          name: 'Tomato',
          eligible: true,
          sowing_summary: null,
          transplant_summary: null,
          entry_disclaimer: 'Disclaimer',
          reason_summary: 'Summary',
          reason_parts: {},
          labels: { sowing: 'Sow', transplanting: 'Transplant' },
          sowing_windows: [],
          transplant_windows: [],
          sowing_stage_id: null,
          transplant_stage_id: null,
          crop_stages: [],
        },
        prediction: { generated_at: '1788855795', prediction_end_date: '2027-12-31' },
      }),
    );

    fixture = TestBed.createComponent(EntryScheduleDetailComponent);
    translate.setTranslation('en', {
      'entrySchedule.predictionFresh': 'Forecast updated',
      'entrySchedule.predictionUntil': 'Valid through',
    });
    translate.use('en');
    fixture.detectChanges();
    await fixture.whenStable();
    fixture.detectChanges();

    const chips = Array.from(
      fixture.nativeElement.querySelectorAll('.es-meta-chip'),
    ) as HTMLElement[];
    const freshChip = chips.find((el) => el.textContent?.includes('Forecast updated'));
    expect(freshChip).toBeTruthy();
    expect(freshChip!.textContent).not.toContain('1788855795');
    expect(freshChip!.textContent).toMatch(/2026/);
  });

  it('renders breadcrumb with farm list link and crop name instead of inline back link', async () => {
    getEntryScheduleCrop.mockReturnValue(
      of({
        farm: { id: 3, name: 'Farm A', latitude: 35, longitude: 139, region: 'jp' },
        crop: {
          id: 7,
          name: 'Tomato',
          eligible: true,
          sowing_summary: null,
          transplant_summary: null,
          entry_disclaimer: 'Disclaimer',
          reason_summary: 'Summary',
          reason_parts: {},
          labels: { sowing: 'Sow', transplanting: 'Transplant' },
          sowing_windows: [],
          transplant_windows: [],
          sowing_stage_id: null,
          transplant_stage_id: null,
          crop_stages: [],
        },
        prediction: {},
      }),
    );

    fixture = TestBed.createComponent(EntryScheduleDetailComponent);
    translate.setTranslation('en', {
      'entrySchedule.title': 'Entry schedule',
      'entrySchedule.detailTitle': 'Crop schedule',
    });
    translate.use('en');
    fixture.detectChanges();
    await fixture.whenStable();
    fixture.detectChanges();

    const backLink = fixture.nativeElement.querySelector(
      'a.master-context-header__back',
    ) as HTMLAnchorElement;
    expect(backLink).toBeTruthy();
    expect(backLink.getAttribute('href')).toBe('/entry-schedule/farm/3');
    expect(backLink.textContent?.trim()).toBe('Entry schedule');

    const farmLink = fixture.nativeElement.querySelector(
      'a.master-context-header__link',
    ) as HTMLAnchorElement;
    expect(farmLink?.getAttribute('href')).toBe('/entry-schedule/farm/3');
    expect(farmLink?.textContent?.trim()).toBe('Farm A');

    const current = fixture.nativeElement.querySelector('[aria-current="page"]');
    expect(current?.textContent?.trim()).toBe('Tomato');
    expect(fixture.nativeElement.querySelector('a.link-inline')).toBeNull();
    expect(fixture.nativeElement.textContent).not.toContain('Back to list');
  });

  it('renders growth stages without duplicate list numbering', async () => {
    getEntryScheduleCrop.mockReturnValue(
      of({
        farm: { id: 3, name: 'Farm', latitude: 0, longitude: 0, region: 'jp' },
        crop: {
          id: 7,
          name: 'Tomato',
          eligible: true,
          sowing_summary: null,
          transplant_summary: null,
          entry_disclaimer: 'Disclaimer',
          reason_summary: 'Summary',
          labels: { sowing: 'Sow', transplanting: 'Transplant' },
          sowing_windows: [],
          transplant_windows: [],
          reason_parts: {},
          sowing_stage_id: null,
          transplant_stage_id: null,
          crop_stages: [
            { id: 1, name: 'Germination', order: 1 },
            { id: 2, name: 'Vegetative growth', order: 2 }
          ]
        },
        prediction: {}
      })
    );

    fixture = TestBed.createComponent(EntryScheduleDetailComponent);
    translate.setTranslation('en', {
      'entrySchedule.title': 'Entry schedule',
      'entrySchedule.detailTitle': 'Crop schedule',
      'entrySchedule.stages': 'Growth stages'
    });
    translate.use('en');
    fixture.detectChanges();
    await fixture.whenStable();
    fixture.detectChanges();

    const items = fixture.nativeElement.querySelectorAll('.stage-list li');
    expect(items.length).toBe(2);
    expect(items[0].textContent?.trim()).toBe('Germination');
    expect(items[1].textContent?.trim()).toBe('Vegetative growth');
    expect(fixture.nativeElement.textContent).not.toMatch(/\b1\.\s+1\./);
  });

  it('shows public plan CTA that hands off cropId to select-crop wizard', async () => {
    const router = TestBed.inject(Router);
    const navigateSpy = vi.spyOn(router, 'navigate');
    const publicPlanStore = TestBed.inject(PublicPlanStore);
    getEntryScheduleCrop.mockReturnValue(
      of({
        farm: { id: 3, name: 'Farm', latitude: 35, longitude: 139, region: 'jp' },
        crop: {
          id: 7,
          name: 'Tomato',
          eligible: true,
          sowing_summary: null,
          transplant_summary: null,
          entry_disclaimer: 'Disclaimer',
          reason_summary: 'Summary',
          labels: { sowing: 'Sow', transplanting: 'Transplant' },
          sowing_windows: [],
          transplant_windows: [],
          reason_parts: {},
          sowing_stage_id: null,
          transplant_stage_id: null,
          crop_stages: []
        },
        prediction: {}
      })
    );

    fixture = TestBed.createComponent(EntryScheduleDetailComponent);
    translate.setTranslation('en', {
      entrySchedule: {
        title: 'Entry schedule',
        detailTitle: 'Crop schedule',
        ctaPublicPlan: 'Create free plan with this crop'
      }
    });
    translate.use('en');
    fixture.detectChanges();
    await fixture.whenStable();
    fixture.detectChanges();

    const cta = fixture.nativeElement.querySelector(
      '.es-detail-cta-public-plan'
    ) as HTMLButtonElement;
    expect(cta).toBeTruthy();
    expect(cta.textContent?.trim()).toBe('Create free plan with this crop');

    cta.click();
    expect(publicPlanStore.state.farm?.id).toBe(3);
    expect(publicPlanStore.state.pendingCropId).toBe(7);
    expect(navigateSpy).toHaveBeenCalledWith(['/public-plans/select-crop']);
  });

  it('derives gantt bounds from phase_segments when sow and transplant windows are empty', () => {
    fixture.detectChanges();
    const component = fixture.componentInstance;
    component.control = {
      loading: false,
      errorKey: null,
      errorIsWarmup: false,
      warmupMessageKey: null,
      data: {
        farm: { id: 3, name: 'Farm', latitude: 35, longitude: 139, region: 'jp' },
        prediction: {},
        crop: {
          id: 7,
          name: 'Tomato',
          eligible: true,
          sowing_summary: null,
          transplant_summary: null,
          entry_disclaimer: 'Disclaimer',
          reason_summary: 'Summary',
          labels: { sowing: 'Sow', transplanting: 'Transplant' },
          sowing_windows: [],
          transplant_windows: [],
          phase_segments: [
            {
              phase_key: 'harvest',
              start_date: '2026-05-11',
              end_date: '2026-09-07',
              label: 'Harvest',
              empty_reason: null
            }
          ],
          reason_parts: {},
          sowing_stage_id: null,
          transplant_stage_id: null,
          crop_stages: []
        }
      }
    };

    const bounds = component.detailGanttContext();

    expect(bounds).not.toBeNull();
    expect(bounds?.yearLabel).toBe('2026');
  });

  it('shows sign-in callout with modal button when guest', async () => {
    authUser = null;
    getEntryScheduleCrop.mockReturnValue(
      of({
        farm: { id: 3, name: 'Farm', latitude: 35, longitude: 139, region: 'jp' },
        crop: {
          id: 7,
          name: 'Tomato',
          eligible: true,
          sowing_summary: null,
          transplant_summary: null,
          entry_disclaimer: 'Disclaimer',
          reason_summary: 'Summary',
          labels: { sowing: 'Sow', transplanting: 'Transplant' },
          sowing_windows: [],
          transplant_windows: [],
          reason_parts: {},
          sowing_stage_id: null,
          transplant_stage_id: null,
          crop_stages: []
        },
        prediction: {}
      })
    );

    Object.defineProperty(window, 'location', {
      value: {
        href: 'http://localhost:4200/entry-schedule/crop/7?farmId=3',
        pathname: '/entry-schedule/crop/7',
        origin: 'http://localhost:4200'
      },
      writable: true,
      configurable: true
    });

    fixture = TestBed.createComponent(EntryScheduleDetailComponent);
    translate.setTranslation('en', {
      'entrySchedule.ctaPublicPlan': 'Create free plan with this crop',
      'entrySchedule.signinCallout.lead': 'Sign in to save and track your plans.',
      'entrySchedule.signinCallout.cta': 'Sign in',
      'entrySchedule.signinCallout.modal_title': 'Start managing {{cropName}} and logging work',
      'entrySchedule.signinCallout.modal_description': 'After sign-in you return to this crop timing guide.'
    });
    translate.use('en');
    fixture.detectChanges();
    await fixture.whenStable();
    fixture.detectChanges();

    const callout = fixture.nativeElement.querySelector('.es-detail-signin-callout');
    expect(callout).toBeTruthy();
    expect(callout.getAttribute('role')).toBe('region');

    const loginButton = fixture.nativeElement.querySelector(
      'button.es-detail-signin-link'
    ) as HTMLButtonElement;
    expect(loginButton).toBeTruthy();
    expect(loginButton.classList.contains('btn-primary')).toBe(true);
    expect(loginButton.textContent?.trim()).toBe('Sign in');
    expect(fixture.nativeElement.textContent).toContain('Sign in to save and track your plans.');

    loginButton.click();
    fixture.detectChanges();

    const host = fixture.debugElement.query(By.directive(SignInContextModalHostComponent))
      .componentInstance as SignInContextModalHostComponent;
    expect(host.open).toBe(true);
    expect(host.contextTitle).toContain('Tomato');
    expect(host.returnToUrl).toBe('http://localhost:4200/entry-schedule/crop/7?farmId=3');
  });

  it('hides sign-in callout when user is logged in', async () => {
    authUser = {
      id: 1,
      name: 'User',
      email: 'user@example.com',
      avatar_url: null,
      admin: false
    };
    getEntryScheduleCrop.mockReturnValue(
      of({
        farm: { id: 3, name: 'Farm', latitude: 35, longitude: 139, region: 'jp' },
        crop: {
          id: 7,
          name: 'Tomato',
          eligible: true,
          sowing_summary: null,
          transplant_summary: null,
          entry_disclaimer: 'Disclaimer',
          reason_summary: 'Summary',
          labels: { sowing: 'Sow', transplanting: 'Transplant' },
          sowing_windows: [],
          transplant_windows: [],
          reason_parts: {},
          sowing_stage_id: null,
          transplant_stage_id: null,
          crop_stages: []
        },
        prediction: {}
      })
    );

    fixture = TestBed.createComponent(EntryScheduleDetailComponent);
    translate.setTranslation('en', {
      'entrySchedule.signinCallout.lead': 'Sign in to save and track your plans.',
      'entrySchedule.signinCallout.cta': 'Sign in'
    });
    translate.use('en');
    fixture.detectChanges();
    await fixture.whenStable();
    fixture.detectChanges();

    expect(fixture.nativeElement.querySelector('.es-detail-signin-callout')).toBeNull();
  });

  it('shows crop setup link when user is logged in', async () => {
    authUser = {
      id: 1,
      name: 'User',
      email: 'user@example.com',
      avatar_url: null,
      admin: false
    };

    getEntryScheduleCrop.mockReturnValue(
      of({
        farm: { id: 3, name: 'Farm', latitude: 35, longitude: 139, region: 'jp' },
        crop: {
          id: 7,
          name: 'Tomato',
          eligible: true,
          sowing_summary: null,
          transplant_summary: null,
          entry_disclaimer: 'Disclaimer',
          reason_summary: 'Summary',
          labels: { sowing: 'Sow', transplanting: 'Transplant' },
          sowing_windows: [],
          transplant_windows: [],
          reason_parts: {},
          sowing_stage_id: null,
          transplant_stage_id: null,
          crop_stages: []
        },
        prediction: {}
      })
    );

    fixture = TestBed.createComponent(EntryScheduleDetailComponent);
    translate.setTranslation('en', {
      entrySchedule: {
        title: 'Entry schedule',
        detailTitle: 'Crop schedule',
        ctaCropSetup: 'Improve crop master'
      }
    });
    translate.use('en');
    fixture.detectChanges();
    await fixture.whenStable();
    fixture.detectChanges();

    const link = fixture.nativeElement.querySelector(
      'a.es-detail-cta-setup'
    ) as HTMLAnchorElement;
    expect(link).toBeTruthy();
    expect(link.getAttribute('href')).toBe('/crops/7/setup_proposal');
    expect(link.textContent?.trim()).toBe('Improve crop master');
  });

  it('shows warmup loading UI when errorIsWarmup is set', async () => {
    fixture.detectChanges();
    const component = fixture.componentInstance;
    component.control = {
      loading: false,
      errorKey: BACKEND_WARMUP_I18N.database,
      errorIsWarmup: true,
      warmupMessageKey: BACKEND_WARMUP_I18N.database,
      data: null
    };
    fixture.detectChanges();
    await fixture.whenStable();

    expect(fixture.nativeElement.querySelector('app-backend-warmup-loading')).toBeTruthy();
    expect(fixture.nativeElement.querySelector('.error-message')).toBeNull();
  });
});
