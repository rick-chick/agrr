import { describe, it, beforeEach, afterEach, expect, vi } from 'vitest';
import { environment } from '../../environments/environment';
import {
  GoogleAnalyticsService,
  isGoogleAnalyticsAllowedHost
} from './google-analytics.service';

function stubHostname(hostname: string): void {
  Object.defineProperty(window, 'location', {
    value: { ...window.location, hostname },
    writable: true,
    configurable: true
  });
}

describe('isGoogleAnalyticsAllowedHost', () => {
  it.each([
    ['agrr.net', true],
    ['www.agrr.net', true],
    ['localhost', false],
    ['127.0.0.1', false],
    ['', false],
    ['agrr-test.net', false],
    ['evil.agrr.net', false],
    ['agrr.net.evil.com', false]
  ])('returns %s => %s', (hostname, expected) => {
    expect(isGoogleAnalyticsAllowedHost(hostname)).toBe(expected);
  });
});

describe('GoogleAnalyticsService', () => {
  let service: GoogleAnalyticsService;
  let storage: Record<string, string>;

  beforeEach(() => {
    stubHostname('agrr.net');
    storage = {};
    vi.stubGlobal('localStorage', {
      getItem: vi.fn((key: string) => (key in storage ? storage[key] : null)),
      setItem: vi.fn((key: string, value: string) => {
        storage[key] = value;
      }),
      removeItem: vi.fn((key: string) => {
        delete storage[key];
      }),
      clear: vi.fn(() => {
        storage = {};
      })
    });
    environment.enableGoogleAnalytics = true;
    environment.googleAnalyticsMeasurementId = 'G-WNLSL6W4ZT';
    service = new GoogleAnalyticsService();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    delete window.gtag;
    delete window.loadAdSense;
    delete window.dataLayer;
    environment.enableGoogleAnalytics = false;
    environment.googleAdsId = '';
    environment.googleAdsLoginConversionSendTo = '';
    delete window.GOOGLE_ADS_CONVERSION_ID;
    delete window.GOOGLE_ADS_LOGIN_CONVERSION_SEND_TO;
  });

  it('applies stored consent when available', () => {
    window.gtag = vi.fn();
    storage['cookieConsentStatus'] = 'denied';

    service.applyStoredConsent();

    expect(window.gtag).toHaveBeenCalledWith(
      'consent',
      'update',
      expect.objectContaining({
        ad_storage: 'denied',
        analytics_storage: 'denied'
      })
    );
    expect(window.loadAdSense).toBeUndefined();
  });

  it('stores consent and triggers loadAdSense when granted', () => {
    window.gtag = vi.fn();
    window.loadAdSense = vi.fn();

    service.updateConsent(true);

    expect(storage['cookieConsentStatus']).toBe('granted');
    expect(window.gtag).toHaveBeenCalledWith(
      'consent',
      'update',
      expect.objectContaining({
        ad_storage: 'granted',
        analytics_storage: 'granted'
      })
    );
    expect(window.loadAdSense).toHaveBeenCalled();
  });

  it('tracks page views using page_view event (not repeated config)', () => {
    window.gtag = vi.fn();

    service.trackPageView('/foo');

    expect(window.gtag).toHaveBeenCalledWith(
      'event',
      'page_view',
      expect.objectContaining({
        page_path: '/foo',
        anonymize_ip: true
      })
    );
  });

  it('falls back to dataLayer when gtag is unavailable', () => {
    window.dataLayer = [];

    service.trackPageView('/bar');

    expect(window.dataLayer?.length).toBeGreaterThan(0);
    const first = window.dataLayer?.[0];
    expect(Array.from(first as ArrayLike<unknown>)).toEqual([
      'event',
      'page_view',
      expect.objectContaining({ page_path: '/bar' })
    ]);
  });

  it('does nothing when the environment disables analytics', () => {
    environment.enableGoogleAnalytics = false;
    service = new GoogleAnalyticsService();
    window.gtag = vi.fn();

    service.trackPageView('/disabled');

    expect(window.gtag).not.toHaveBeenCalled();
  });

  it('configures Google Ads tag when googleAdsId is set', () => {
    window.gtag = vi.fn();
    environment.googleAdsId = 'AW-TEST123';
    service = new GoogleAnalyticsService();

    expect(window.gtag).toHaveBeenCalledWith(
      'config',
      'AW-TEST123',
      expect.objectContaining({
        send_page_view: false
      })
    );
  });

  it('tracks Google Ads conversion with trimmed send_to', () => {
    window.gtag = vi.fn();
    service.trackAdsConversion({ send_to: ' AW-1/label ', value: 10, currency: 'JPY' });

    expect(window.gtag).toHaveBeenCalledWith(
      'event',
      'conversion',
      expect.objectContaining({
        send_to: 'AW-1/label',
        value: 10,
        currency: 'JPY'
      })
    );
  });

  it('skips conversion when send_to is empty', () => {
    window.gtag = vi.fn();
    service.trackAdsConversion({ send_to: '   ' });
    expect(window.gtag).not.toHaveBeenCalledWith('event', 'conversion', expect.anything());
  });

  describe('production hostname gate (fail-closed)', () => {
    const measurementId = 'G-WNLSL6W4ZT';

    beforeEach(() => {
      environment.enableGoogleAnalytics = true;
      environment.googleAnalyticsMeasurementId = measurementId;
    });

    it('does not initialize on localhost when enableGoogleAnalytics is true', () => {
      stubHostname('localhost');
      document.head.querySelectorAll(`script[data-ga="${measurementId}"]`).forEach((el) => el.remove());
      const gtag = vi.fn();
      window.gtag = gtag;

      const localService = new GoogleAnalyticsService();

      expect(document.head.querySelector(`script[data-ga="${measurementId}"]`)).toBeNull();
      expect(gtag).not.toHaveBeenCalledWith('config', measurementId, expect.anything());

      localService.trackPageView('/local');
      expect(gtag).not.toHaveBeenCalledWith('event', 'page_view', expect.anything());

      localService.trackEvent('ux_click', { foo: 1 });
      expect(gtag).not.toHaveBeenCalledWith('event', 'ux_click', expect.anything());

      localService.trackAdsConversion({ send_to: 'AW-1/label' });
      expect(gtag).not.toHaveBeenCalledWith('event', 'conversion', expect.anything());
    });
  });
});
