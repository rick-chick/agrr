import { ComponentFixture, TestBed } from '@angular/core/testing';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PublicPlanGuestPreviewReloadBridgeComponent } from './public-plan-guest-preview-reload-bridge.component';

describe('PublicPlanGuestPreviewReloadBridgeComponent', () => {
  let component: PublicPlanGuestPreviewReloadBridgeComponent;
  let fixture: ComponentFixture<PublicPlanGuestPreviewReloadBridgeComponent>;

  beforeEach(async () => {
    await TestBed.configureTestingModule({
      imports: [PublicPlanGuestPreviewReloadBridgeComponent]
    }).compileComponents();
    fixture = TestBed.createComponent(PublicPlanGuestPreviewReloadBridgeComponent);
    component = fixture.componentInstance;
    component.enabled = true;
    fixture.detectChanges();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('debounces reload token for enabled guest mutations', () => {
    vi.useFakeTimers();
    const tokens: number[] = [];
    const unsaved: boolean[] = [];
    component.reloadTokenChange.subscribe((value) => tokens.push(value));
    component.unsavedEditsChange.subscribe((value) => unsaved.push(value));

    component.onPlanMutated();
    expect(unsaved).toEqual([true]);
    expect(tokens).toEqual([]);

    vi.advanceTimersByTime(3500);
    expect(tokens).toEqual([1]);
  });

  it('cancels pending reload on destroy', () => {
    vi.useFakeTimers();
    const tokens: number[] = [];
    component.reloadTokenChange.subscribe((value) => tokens.push(value));

    component.onPlanMutated();
    component.ngOnDestroy();
    vi.advanceTimersByTime(5000);
    expect(tokens).toEqual([]);
  });

  it('ignores mutations when disabled', () => {
    vi.useFakeTimers();
    component.enabled = false;
    const tokens: number[] = [];
    const unsaved: boolean[] = [];
    component.reloadTokenChange.subscribe((value) => tokens.push(value));
    component.unsavedEditsChange.subscribe((value) => unsaved.push(value));

    component.onPlanMutated();
    vi.advanceTimersByTime(5000);

    expect(unsaved).toEqual([]);
    expect(tokens).toEqual([]);
  });

  it('respects custom debounceMs before emitting reload token', () => {
    vi.useFakeTimers();
    component.debounceMs = 1200;
    const tokens: number[] = [];
    component.reloadTokenChange.subscribe((value) => tokens.push(value));

    component.onPlanMutated();
    vi.advanceTimersByTime(1199);
    expect(tokens).toEqual([]);

    vi.advanceTimersByTime(1);
    expect(tokens).toEqual([1]);
  });

  it('coalesces rapid mutations into one reload token', () => {
    vi.useFakeTimers();
    const tokens: number[] = [];
    component.reloadTokenChange.subscribe((value) => tokens.push(value));

    component.onPlanMutated();
    vi.advanceTimersByTime(1000);
    component.onPlanMutated();
    vi.advanceTimersByTime(1000);
    component.onPlanMutated();
    vi.advanceTimersByTime(3500);

    expect(tokens).toEqual([1]);
  });
});