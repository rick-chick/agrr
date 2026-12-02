import { Component, EventEmitter, Input, Output, inject } from '@angular/core';
import { TranslateService } from '@ngx-translate/core';
import { SignInContextModalComponent } from './sign-in-context-modal.component';

export type SignInContextModalCopy = {
  titleKey: string;
  descriptionKey: string;
  titleParams?: Record<string, unknown>;
};

@Component({
  selector: 'app-sign-in-context-modal-host',
  standalone: true,
  imports: [SignInContextModalComponent],
  template: `
    <app-sign-in-context-modal
      [open]="open"
      [contextTitle]="contextTitle"
      [contextDescription]="contextDescription"
      [returnToUrl]="returnToUrl"
      [showAutoSaveNotice]="showAutoSaveNotice"
      (closed)="handleClosed()"
    />
  `
})
export class SignInContextModalHostComponent {
  private readonly translate = inject(TranslateService);

  @Input() showAutoSaveNotice = false;
  @Output() readonly closed = new EventEmitter<void>();

  open = false;
  contextTitle = '';
  contextDescription = '';
  returnToUrl = '';

  openWithCopy(copy: SignInContextModalCopy): void {
    this.contextTitle = this.translate.instant(copy.titleKey, copy.titleParams);
    this.contextDescription = this.translate.instant(copy.descriptionKey);
    this.returnToUrl = typeof window !== 'undefined' ? window.location.href : '';
    this.open = true;
  }

  openWithStrings(contextTitle: string, contextDescription: string, returnToUrl?: string): void {
    this.contextTitle = contextTitle;
    this.contextDescription = contextDescription;
    this.returnToUrl =
      returnToUrl ?? (typeof window !== 'undefined' ? window.location.href : '');
    this.open = true;
  }

  close(): void {
    this.open = false;
  }

  handleClosed(): void {
    this.close();
    this.closed.emit();
  }
}