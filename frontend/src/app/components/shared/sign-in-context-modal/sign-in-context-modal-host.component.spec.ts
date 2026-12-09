import { ComponentFixture, TestBed } from '@angular/core/testing';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { SignInContextModalHostComponent } from './sign-in-context-modal-host.component';

describe('SignInContextModalHostComponent', () => {
  let fixture: ComponentFixture<SignInContextModalHostComponent>;
  let component: SignInContextModalHostComponent;

  beforeEach(async () => {
    await TestBed.configureTestingModule({
      imports: [SignInContextModalHostComponent, TranslateModule.forRoot()]
    }).compileComponents();
    fixture = TestBed.createComponent(SignInContextModalHostComponent);
    component = fixture.componentInstance;
    const translate = TestBed.inject(TranslateService);
    translate.setTranslation('en', {
      'test.title': 'Hello {{name}}',
      'test.description': 'Please sign in'
    });
    translate.use('en');
    fixture.detectChanges();
  });

  it('opens modal with translated copy', () => {
    component.openWithCopy({
      titleKey: 'test.title',
      descriptionKey: 'test.description',
      titleParams: { name: 'Tomato' }
    });
    expect(component.open).toBe(true);
    expect(component.contextTitle).toBe('Hello Tomato');
    expect(component.contextDescription).toBe('Please sign in');
  });

  it('openWithCopy defaults returnToUrl to current page href', () => {
    const pageHref = 'http://localhost:4200/public-plans/results?planId=9';
    vi.stubGlobal('window', { location: { href: pageHref } });

    component.openWithCopy({
      titleKey: 'test.title',
      descriptionKey: 'test.description'
    });

    expect(component.returnToUrl).toBe(pageHref);
    vi.unstubAllGlobals();
  });

  it('close hides modal without emitting closed', () => {
    const closed = vi.fn();
    component.closed.subscribe(closed);
    component.openWithStrings('T', 'D');
    component.close();

    expect(component.open).toBe(false);
    expect(closed).not.toHaveBeenCalled();
  });

  it('openWithStrings uses explicit returnToUrl when provided', () => {
    component.openWithStrings('Title', 'Body', 'https://example.com/return');

    expect(component.open).toBe(true);
    expect(component.contextTitle).toBe('Title');
    expect(component.contextDescription).toBe('Body');
    expect(component.returnToUrl).toBe('https://example.com/return');
  });

  it('emits closed after child modal closes', () => {
    const closed = vi.fn();
    component.closed.subscribe(closed);
    component.openWithStrings('T', 'D', '/x');
    component.handleClosed();

    expect(component.open).toBe(false);
    expect(closed).toHaveBeenCalledTimes(1);
  });
});