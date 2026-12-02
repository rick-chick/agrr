import { ComponentFixture, TestBed } from '@angular/core/testing';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { beforeEach, describe, expect, it } from 'vitest';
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
});