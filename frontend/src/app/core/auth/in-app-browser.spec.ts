import { describe, expect, it } from 'vitest';
import { detectInAppBrowser } from './in-app-browser';

describe('detectInAppBrowser', () => {
  const chromeDesktop =
    'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36';

  it('returns null for standard desktop Chrome', () => {
    expect(detectInAppBrowser(chromeDesktop)).toBeNull();
  });

  it('detects LINE in-app browser', () => {
    expect(
      detectInAppBrowser(
        'Mozilla/5.0 (iPhone; CPU iPhone OS 16_0 like Mac OS X) Line/13.0.0'
      )
    ).toBe('line');
  });

  it('detects Instagram in-app browser', () => {
    expect(
      detectInAppBrowser(
        'Mozilla/5.0 (iPhone; CPU iPhone OS 16_0 like Mac OS X) Instagram 250.0.0.0.0'
      )
    ).toBe('instagram');
  });

  it('detects Facebook in-app browser', () => {
    expect(
      detectInAppBrowser('Mozilla/5.0 (Linux; Android 12) FBAN/FBAV/1.0')
    ).toBe('facebook');
  });

  it('detects X/Twitter in-app browser', () => {
    expect(
      detectInAppBrowser(
        'Mozilla/5.0 (iPhone; CPU iPhone OS 16_0 like Mac OS X) Twitter for iPhone'
      )
    ).toBe('twitter');
  });

  it('detects TikTok in-app browser', () => {
    expect(
      detectInAppBrowser(
        'Mozilla/5.0 (Linux; Android 12; wv) TikTok 26.0.0'
      )
    ).toBe('tiktok');
  });

  it('detects Android WebView via ; wv)', () => {
    expect(
      detectInAppBrowser(
        'Mozilla/5.0 (Linux; Android 12; wv) AppleWebKit/537.36 Chrome/120.0.0.0'
      )
    ).toBe('android_webview');
  });

  it('returns null for empty or whitespace user agent', () => {
    expect(detectInAppBrowser('')).toBeNull();
    expect(detectInAppBrowser('   ')).toBeNull();
  });

  it('detects Facebook IAB via FB_IAB token', () => {
    expect(detectInAppBrowser('Mozilla/5.0 FB_IAB/1.0')).toBe('facebook');
  });

  it('prefers LINE over generic Android WebView marker', () => {
    expect(detectInAppBrowser('Line/12.0 (Linux; Android 12; wv)')).toBe('line');
  });
});