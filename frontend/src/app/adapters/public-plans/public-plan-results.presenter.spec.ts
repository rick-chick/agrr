import { TestBed } from '@angular/core/testing';
import { describe, it, expect, beforeEach, afterEach } from 'vitest';
import { PublicPlanResultsPresenter } from './public-plan-results.presenter';
import { PublicPlanResultsView, PublicPlanResultsViewState } from '../../components/public-plans/public-plan-results.view';
import { TranslateModule } from '@ngx-translate/core';

describe('PublicPlanResultsPresenter', () => {
  let presenter: PublicPlanResultsPresenter;
  let view: PublicPlanResultsView;
  let lastControl: PublicPlanResultsViewState | null;

  beforeEach(() => {
    TestBed.resetTestingModule();

    TestBed.configureTestingModule({
      imports: [TranslateModule.forRoot()],
      providers: [PublicPlanResultsPresenter]
    });

    presenter = TestBed.inject(PublicPlanResultsPresenter);
    lastControl = null;
    view = {
      get control(): PublicPlanResultsViewState {
        return lastControl ?? {
          loading: true,
          error: null,
data: null,
          savedPrivatePlanId: null,
          pendingErrorFlash: null,
          pendingSuccessFlash: null,
          pendingNavigation: null,
          signInModal: {
            open: false,
            contextTitle: '',
            contextDescription: '',
            returnToUrl: ''
          }
        };
      },
      set control(value: PublicPlanResultsViewState) {
        lastControl = value;
      }
    };
    presenter.setView(view);
  });

  afterEach(() => {
    sessionStorage.clear();
  });

  describe('SavePublicPlanOutputPort', () => {
    it('stores saved private plan id and success flash when cultivation_plan_id is returned', () => {
      presenter.present({
        message: 'Plan saved successfully',
        plan_reused: false,
        cultivation_plan_id: 99
      });

      expect(lastControl!.savedPrivatePlanId).toBe(99);
      expect(lastControl!.pendingNavigation).toBeNull();
      expect(lastControl!.pendingSuccessFlash).toEqual({
        type: 'success',
        text: 'Plan saved successfully'
      });
    });

    it('stores null saved private plan id when cultivation_plan_id is absent', () => {
      presenter.present({ message: 'Plan saved successfully', plan_reused: false });

      expect(lastControl!.savedPrivatePlanId).toBeNull();
      expect(lastControl!.pendingNavigation).toBeNull();
      expect(lastControl!.pendingSuccessFlash).toEqual({
        type: 'success',
        text: 'Plan saved successfully'
      });
    });

    it('stores saved private plan id when plan_reused', () => {
      presenter.present({
        message: 'Plan already exists',
        plan_reused: true,
        cultivation_plan_id: 42
      });

      expect(lastControl!.savedPrivatePlanId).toBe(42);
      expect(lastControl!.pendingNavigation).toBeNull();
      expect(lastControl!.pendingSuccessFlash).toEqual({
        type: 'success',
        text: 'Plan already exists'
      });
    });

    it('keeps gantt data and only flashes on save error when data is already loaded', () => {
      lastControl = {
        loading: false,
        error: null,
data: { id: 1 } as never,
        savedPrivatePlanId: null,
        pendingErrorFlash: null,
        pendingSuccessFlash: null,
        pendingNavigation: null,
        signInModal: {
          open: false,
          contextTitle: '',
          contextDescription: '',
          returnToUrl: ''
        }
      };

      presenter.onError({ message: 'Failed to save plan' });

      expect(lastControl!.pendingErrorFlash).toEqual({ type: 'error', text: 'Failed to save plan' });
      expect(lastControl!.data).toEqual({ id: 1 });
      expect(lastControl!.error).toBeNull();
    });

    it('replaces view with error state on load error when data is absent', () => {
      presenter.onError({ message: 'common.api_error.not_found' });

      expect(lastControl!.loading).toBe(false);
      expect(lastControl!.error).toBe('common.api_error.not_found');
      expect(lastControl!.data).toBeNull();
      expect(lastControl!.pendingErrorFlash).toBeNull();
    });

    it('surfaces backend warmup i18n key on load error for recovery CTAs', () => {
      presenter.onError({ message: 'common.backend_warmup.database' });

      expect(lastControl!.loading).toBe(false);
      expect(lastControl!.error).toBe('common.backend_warmup.database');
      expect(lastControl!.data).toBeNull();
    });
  });

  describe('InitiatePublicPlanSaveOutputPort', () => {
    it('opens sign-in modal with returnToUrl from caller', () => {
      const returnToUrl = 'https://agrr.net/public-plans/results?planId=7';

      presenter.presentSignInRequired({ returnToUrl });

      expect(lastControl!.signInModal).toEqual({
        open: true,
        contextTitle: 'public_plans.results.sign_in_modal.save_plan_title',
        contextDescription: 'public_plans.results.sign_in_modal.save_plan_description',
        returnToUrl
      });
    });

    it('preserves other control fields when opening sign-in modal', () => {
      lastControl = {
        loading: false,
        error: null,
        data: { id: 1 } as never,
        savedPrivatePlanId: null,
        pendingErrorFlash: null,
        pendingSuccessFlash: null,
        pendingNavigation: null,
        signInModal: {
          open: false,
          contextTitle: '',
          contextDescription: '',
          returnToUrl: ''
        }
      };

      presenter.presentSignInRequired({ returnToUrl: 'https://example.com/same-page' });

      expect(lastControl!.data).toEqual({ id: 1 });
      expect(lastControl!.signInModal.returnToUrl).toBe('https://example.com/same-page');
      expect(lastControl!.signInModal.open).toBe(true);
    });
  });
});
