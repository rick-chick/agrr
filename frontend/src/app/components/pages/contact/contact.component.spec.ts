import { Component } from '@angular/core';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { TranslateModule, TranslateService } from '@ngx-translate/core';
import { beforeEach, describe, expect, it } from 'vitest';

import { ContactComponent } from './contact.component';

@Component({
  selector: 'app-contact-form',
  template: '<div data-testid="contact-form-stub"></div>',
  standalone: true
})
class ContactFormStub {}

const contactTranslation = {
  pages: {
    contact: {
      heading: 'Contact Us',
      intro: 'Please contact us regarding AGRR.',
      email_section_title: 'Contact Form',
      email_intro: 'Please contact us using the form below.',
      email_note: '* We typically respond within 1-3 business days.',
      notes_title: 'Notes for Inquiries',
      notes: ['Include your account email if you have one.'],
      faq_title: 'FAQ',
      faq_intro: 'Common questions:',
      faq_items: [{ question: 'Cannot log in?', answer: 'Check Google sign-in.' }],
      footer_message: 'Thank you for using AGRR.'
    }
  }
};

describe('ContactComponent', () => {
  let fixture: ComponentFixture<ContactComponent>;

  beforeEach(async () => {
    TestBed.overrideComponent(ContactComponent, {
      set: { imports: [TranslateModule, ContactFormStub] }
    });

    await TestBed.configureTestingModule({
      imports: [ContactComponent, TranslateModule.forRoot(), ContactFormStub]
    }).compileComponents();

    const translate = TestBed.inject(TranslateService);
    translate.setTranslation('en', contactTranslation, true);
    translate.use('en');

    fixture = TestBed.createComponent(ContactComponent);
    fixture.detectChanges();
  });

  it('renders the inquiry form section without a published support mailto address', () => {
    const root = fixture.nativeElement as HTMLElement;

    expect(root.querySelector('app-contact-form, [data-testid="contact-form-stub"]')).not.toBeNull();
    expect(root.querySelector('a[href^="mailto:"]')).toBeNull();
    expect(root.textContent).not.toContain('support@agrr.net');

    const sectionTitle = root.querySelector('.info-box-title');
    expect(sectionTitle?.textContent).toContain('Contact Form');
    expect(root.textContent).toContain('Please contact us using the form below.');
    expect(root.textContent).not.toContain('pages.contact.email_section_title');
    expect(root.textContent).not.toContain('pages.contact.email_intro');
  });
});