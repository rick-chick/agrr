import { ComponentFixture, TestBed } from '@angular/core/testing';
import { By } from '@angular/platform-browser';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { beforeEach, describe, expect, it } from 'vitest';
import {
  buildPublicPlanPrivateValueFeatures,
  PublicPlanPrivateValuePreviewComponent
} from './public-plan-private-value-preview.component';

describe('buildPublicPlanPrivateValueFeatures', () => {
  it('lists three private-only value features', () => {
    const features = buildPublicPlanPrivateValueFeatures();
    expect(features).toHaveLength(3);
    expect(features.map((f) => f.featureKey)).toEqual([
      'weather_reschedule',
      'learn_loop',
      'work_gdd_comparison'
    ]);
  });
});

describe('PublicPlanPrivateValuePreviewComponent', () => {
  let fixture: ComponentFixture<PublicPlanPrivateValuePreviewComponent>;
  let translate: TranslateService;

  function emitDetailsToggle(details: HTMLDetailsElement, open: boolean): void {
    details.open = open;
    const detailsDe = fixture.debugElement.query(By.css('details.public-plan-private-value-preview'));
    detailsDe.triggerEventHandler('toggle', { target: details });
  }

  beforeEach(async () => {
    await TestBed.configureTestingModule({
      imports: [PublicPlanPrivateValuePreviewComponent, TranslateModule.forRoot()]
    }).compileComponents();

    translate = TestBed.inject(TranslateService);
    translate.setDefaultLang('ja');
    translate.use('ja');
    translate.setTranslation(
      'ja',
      {
        'public_plans.results.private_value_preview.toggle_summary': 'ログイン後に使える機能（3）',
        'public_plans.results.private_value_preview.lead': 'マイプランに保存すると利用できます。',
        'public_plans.results.private_value_preview.weather_reschedule.title': '天候リスケ',
        'public_plans.results.private_value_preview.weather_reschedule.description':
          '天候変化に合わせて作付け計画を自動提案',
        'public_plans.results.private_value_preview.learn_loop.title': '学習ループ',
        'public_plans.results.private_value_preview.learn_loop.description':
          '実績と計画の差分から次シーズンを改善',
        'public_plans.results.private_value_preview.work_gdd_comparison.title': '作業 GDD 比較',
        'public_plans.results.private_value_preview.work_gdd_comparison.description':
          '計画と記録の GDD を比較して遅延を把握'
      },
      true
    );

    fixture = TestBed.createComponent(PublicPlanPrivateValuePreviewComponent);
  });

  it('renders details expanded by default for guests with three features inside', () => {
    fixture.componentRef.setInput('isLoggedIn', false);
    fixture.detectChanges();

    const details = fixture.nativeElement.querySelector(
      'details.public-plan-private-value-preview'
    );
    expect(details).not.toBeNull();
    expect(details.open).toBe(true);
    expect(fixture.nativeElement.textContent).toContain('ログイン後に使える機能（3）');

    const items = fixture.nativeElement.querySelectorAll(
      '.public-plan-private-value-preview__item'
    );
    expect(items).toHaveLength(3);
    expect(fixture.nativeElement.textContent).toContain('天候リスケ');
    expect(fixture.nativeElement.textContent).toContain('学習ループ');
    expect(fixture.nativeElement.textContent).toContain('作業 GDD 比較');
  });

  it('renders collapsed details when logged in', () => {
    fixture.componentRef.setInput('isLoggedIn', true);
    fixture.detectChanges();

    const details = fixture.nativeElement.querySelector(
      'details.public-plan-private-value-preview'
    );
    expect(details).not.toBeNull();
    expect(details.open).toBe(false);
  });

  it('uses logged-in toggle summary when isLoggedIn is true', () => {
    translate.setTranslation(
      'ja',
      {
        'public_plans.results.private_value_preview.toggle_summary': 'ログイン後に使える機能（3）',
        'public_plans.results.private_value_preview.toggle_summary_logged_in':
          '保存後に使える機能（3）',
        'public_plans.results.private_value_preview.lead': 'マイプランに保存すると利用できます。',
        'public_plans.results.private_value_preview.weather_reschedule.title': '天候リスケ',
        'public_plans.results.private_value_preview.weather_reschedule.description': '説明',
        'public_plans.results.private_value_preview.learn_loop.title': '学習ループ',
        'public_plans.results.private_value_preview.learn_loop.description': '説明',
        'public_plans.results.private_value_preview.work_gdd_comparison.title': '作業 GDD 比較',
        'public_plans.results.private_value_preview.work_gdd_comparison.description': '説明'
      },
      true
    );

    fixture.componentRef.setInput('isLoggedIn', true);
    fixture.detectChanges();

    const text = fixture.nativeElement.textContent ?? '';
    expect(text).toContain('保存後に使える機能（3）');
    expect(text).not.toContain('ログイン後に使える機能（3）');
  });

  it('keeps details open after logged-in user manually opens and detectChanges runs', () => {
    fixture.componentRef.setInput('isLoggedIn', true);
    fixture.detectChanges();

    const details = fixture.nativeElement.querySelector(
      'details.public-plan-private-value-preview'
    ) as HTMLDetailsElement;
    expect(fixture.componentInstance.isOpen).toBe(false);

    emitDetailsToggle(details, true);
    fixture.detectChanges();

    expect(fixture.componentInstance.isOpen).toBe(true);
    expect(details.open).toBe(true);
  });

  it('keeps details closed after guest manually closes and detectChanges runs', () => {
    fixture.componentRef.setInput('isLoggedIn', false);
    fixture.detectChanges();

    const details = fixture.nativeElement.querySelector(
      'details.public-plan-private-value-preview'
    ) as HTMLDetailsElement;
    expect(fixture.componentInstance.isOpen).toBe(true);

    emitDetailsToggle(details, false);
    fixture.detectChanges();

    expect(fixture.componentInstance.isOpen).toBe(false);
    expect(details.open).toBe(false);
  });

  it('collapses details when isLoggedIn changes from false to true', () => {
    fixture.componentRef.setInput('isLoggedIn', false);
    fixture.detectChanges();

    const details = fixture.nativeElement.querySelector(
      'details.public-plan-private-value-preview'
    ) as HTMLDetailsElement;
    emitDetailsToggle(details, false);
    fixture.detectChanges();
    expect(fixture.componentInstance.isOpen).toBe(false);

    fixture.componentRef.setInput('isLoggedIn', true);
    fixture.detectChanges();

    expect(fixture.componentInstance.isOpen).toBe(false);
    expect(details.open).toBe(false);
  });
});
