import { ChangeDetectorRef, Component, EventEmitter, Input, OnDestroy, Output, inject } from '@angular/core';

const DEFAULT_RELOAD_DEBOUNCE_MS = 3500;

@Component({
  selector: 'app-public-plan-guest-preview-reload-bridge',
  standalone: true,
  template: ''
})
export class PublicPlanGuestPreviewReloadBridgeComponent implements OnDestroy {
  private readonly cdr = inject(ChangeDetectorRef);

  @Input() enabled = false;
  @Input() debounceMs = DEFAULT_RELOAD_DEBOUNCE_MS;

  @Output() reloadTokenChange = new EventEmitter<number>();
  @Output() unsavedEditsChange = new EventEmitter<boolean>();

  private reloadToken = 0;
  private reloadTimer: ReturnType<typeof setTimeout> | null = null;

  onPlanMutated(): void {
    if (!this.enabled) {
      return;
    }
    this.unsavedEditsChange.emit(true);
    if (this.reloadTimer !== null) {
      clearTimeout(this.reloadTimer);
    }
    this.reloadTimer = setTimeout(() => {
      this.reloadTimer = null;
      this.reloadToken += 1;
      this.reloadTokenChange.emit(this.reloadToken);
      this.cdr.markForCheck();
    }, this.debounceMs);
    this.cdr.markForCheck();
  }

  ngOnDestroy(): void {
    if (this.reloadTimer !== null) {
      clearTimeout(this.reloadTimer);
      this.reloadTimer = null;
    }
  }
}