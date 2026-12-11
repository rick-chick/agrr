import { afterEach, describe, expect, it, vi } from 'vitest';
import { TranslateService } from '@ngx-translate/core';
import { InitiatePublicPlanSaveUseCase } from './initiate-public-plan-save.usecase';
import { InitiatePublicPlanSaveOutputPort } from './initiate-public-plan-save.output-port';
import { SavePublicPlanUseCase } from './save-public-plan.usecase';

describe('InitiatePublicPlanSaveUseCase', () => {
  const mockTranslate = {
    instant: vi.fn((key: string) => key)
  } as unknown as TranslateService;

  afterEach(() => {
    vi.restoreAllMocks();
    localStorage.clear();
  });

  it('delegates to save use case when logged in', () => {
    const saveExecute = vi.fn();
  const saveUseCase = { execute: saveExecute } as unknown as SavePublicPlanUseCase;
    const output: InitiatePublicPlanSaveOutputPort = {
      presentSignInRequired: vi.fn(),
      presentError: vi.fn()
    };

    const useCase = new InitiatePublicPlanSaveUseCase(output, saveUseCase, mockTranslate);
    useCase.execute({ planId: 9, isLoggedIn: true });

    expect(saveExecute).toHaveBeenCalledWith({ planId: 9 });
    expect(output.presentSignInRequired).not.toHaveBeenCalled();
  });

  it('stores pending and requests sign-in for guests', () => {
    const saveUseCase = { execute: vi.fn() } as unknown as SavePublicPlanUseCase;
    const output: InitiatePublicPlanSaveOutputPort = {
      presentSignInRequired: vi.fn(),
      presentError: vi.fn()
    };

    const useCase = new InitiatePublicPlanSaveUseCase(output, saveUseCase, mockTranslate);
    useCase.execute({ planId: 123, isLoggedIn: false });

    expect(localStorage.getItem('agrr_pending_public_plan_save')).toContain('"planId":123');
    expect(output.presentSignInRequired).toHaveBeenCalledTimes(1);
    expect(saveUseCase.execute).not.toHaveBeenCalled();
  });

  it('forwards returnToUrl to sign-in prompt for guests', () => {
    const saveUseCase = { execute: vi.fn() } as unknown as SavePublicPlanUseCase;
    const presentSignInRequired = vi.fn();
    const useCase = new InitiatePublicPlanSaveUseCase(
      { presentSignInRequired, presentError: vi.fn() },
      saveUseCase,
      mockTranslate
    );

    const returnToUrl = 'https://agrr.net/public-plans/results?planId=9';
    useCase.execute({ planId: 9, isLoggedIn: false, returnToUrl });

    expect(presentSignInRequired).toHaveBeenCalledWith({ returnToUrl });
  });

  it('reports restart error for negative plan id without attempting save', () => {
    const saveExecute = vi.fn();
    const output: InitiatePublicPlanSaveOutputPort = {
      presentSignInRequired: vi.fn(),
      presentError: vi.fn()
    };

    const useCase = new InitiatePublicPlanSaveUseCase(
      output,
      { execute: saveExecute } as unknown as SavePublicPlanUseCase,
      mockTranslate
    );
    useCase.execute({ planId: -1, isLoggedIn: true });

    expect(output.presentError).toHaveBeenCalledWith({
      message: 'public_plans.errors.restart'
    });
    expect(saveExecute).not.toHaveBeenCalled();
  });

  it('reports restart error when plan id is missing', () => {
    const saveUseCase = { execute: vi.fn() } as unknown as SavePublicPlanUseCase;
    const output: InitiatePublicPlanSaveOutputPort = {
      presentSignInRequired: vi.fn(),
      presentError: vi.fn()
    };

    const useCase = new InitiatePublicPlanSaveUseCase(output, saveUseCase, mockTranslate);
    useCase.execute({ planId: 0, isLoggedIn: true });

    expect(output.presentError).toHaveBeenCalledWith({
      message: 'public_plans.errors.restart'
    });
  });

  it('reports storage_unavailable when guest cannot persist pending save', () => {
    const originalLocalStorage = globalThis.localStorage;
    Object.defineProperty(globalThis, 'localStorage', {
      configurable: true,
      value: undefined
    });

    const saveUseCase = { execute: vi.fn() } as unknown as SavePublicPlanUseCase;
    const output: InitiatePublicPlanSaveOutputPort = {
      presentSignInRequired: vi.fn(),
      presentError: vi.fn()
    };

    const useCase = new InitiatePublicPlanSaveUseCase(output, saveUseCase, mockTranslate);
    useCase.execute({ planId: 12, isLoggedIn: false });

    expect(output.presentError).toHaveBeenCalledWith({
      message: 'public_plans.errors.storage_unavailable'
    });
    expect(output.presentSignInRequired).not.toHaveBeenCalled();

    Object.defineProperty(globalThis, 'localStorage', {
      configurable: true,
      value: originalLocalStorage
    });
  });
});