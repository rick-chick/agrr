import { describe, it, expect } from 'vitest';
import {
  buildGoogleOAuthStartUrl,
  buildMockLoginUrl,
  loginErrorMessageKey,
  loginReturnQueryForLocation,
  locationLikeFromRouterUrl,
  navigateTargetFromReturnTo,
  oauthLocationForLogin,
  oauthReturnToUrl,
  requiresAuthForDirectLanding,
  shouldShowPublicPlanAutoSaveBanner
} from './login-auth-urls';

const origin = 'http://localhost:4200';

describe('login-auth-urls', () => {
  it('sets return_to to plans hub when pathname is /login', () => {
    expect(
      oauthReturnToUrl({
        href: `${origin}/login`,
        pathname: '/login',
        origin
      })
    ).toBe(`${origin}/?_post_login=${encodeURIComponent('/plans')}`);
  });

  it('sets return_to to plans hub when pathname is /login/', () => {
    expect(
      oauthReturnToUrl({
        href: `${origin}/login/`,
        pathname: '/login/',
        origin
      })
    ).toBe(`${origin}/?_post_login=${encodeURIComponent('/plans')}`);
  });

  it('sets return_to to plans hub when pathname is home', () => {
    expect(
      oauthReturnToUrl({
        href: `${origin}/`,
        pathname: '/',
        origin
      })
    ).toBe(`${origin}/?_post_login=${encodeURIComponent('/plans')}`);
  });

  it('routes auth-required paths through / with _post_login (no SPA shell mirror)', () => {
    const href = `${origin}/plans?tab=1`;
    expect(
      oauthReturnToUrl({
        href,
        pathname: '/plans',
        origin
      })
    ).toBe(
      `${origin}/?_post_login=${encodeURIComponent('/plans?tab=1')}`
    );
  });

  it('keeps public full-page paths as direct return_to', () => {
    const href = `${origin}/public-plans/results?planId=756`;
    expect(
      oauthReturnToUrl({
        href,
        pathname: '/public-plans/results',
        origin
      })
    ).toBe(href);
  });

  it('requiresAuthForDirectLanding does not treat public-plans as /plans', () => {
    expect(requiresAuthForDirectLanding('/plans')).toBe(true);
    expect(requiresAuthForDirectLanding('/public-plans/results')).toBe(false);
  });

  it('does not treat removed orphan routes as auth-required', () => {
    expect(requiresAuthForDirectLanding('/weather')).toBe(false);
    expect(requiresAuthForDirectLanding('/dashboard')).toBe(false);
  });

  it('requires auth for /api-keys', () => {
    expect(requiresAuthForDirectLanding('/api-keys')).toBe(true);
  });

  it('requires auth for master resource prefixes (Rust AUTH_REQUIRED_PREFIXES parity)', () => {
    for (const path of [
      '/farms',
      '/farms/42',
      '/crops',
      '/fertilizes',
      '/pests',
      '/pesticides',
      '/agricultural_tasks',
      '/interaction_rules'
    ]) {
      expect(requiresAuthForDirectLanding(path), path).toBe(true);
    }
    expect(requiresAuthForDirectLanding('/farms/')).toBe(true);
  });

  it('oauthReturnToUrl hubs master paths through _post_login', () => {
    expect(
      oauthReturnToUrl({
        href: `${origin}/farms/99/edit`,
        pathname: '/farms/99/edit',
        origin
      })
    ).toBe(`${origin}/?_post_login=${encodeURIComponent('/farms/99/edit')}`);
  });

  it('uses return_to query for OAuth when provided', () => {
    const loc = { href: `${origin}/login`, pathname: '/login', origin };
    const plans = `${origin}/plans?x=1`;
    const effective = oauthLocationForLogin(loc, plans);
    const url = buildGoogleOAuthStartUrl('', effective);
    expect(url).toContain(
      `return_to=${encodeURIComponent(`${origin}/?_post_login=${encodeURIComponent('/plans?x=1')}`)}`
    );
  });

  describe('oauthLocationForLogin', () => {
    it('keeps the current location when return_to uses a non-http(s) scheme', () => {
      const loc = { href: `${origin}/login`, pathname: '/login', origin };
      const effective = oauthLocationForLogin(loc, 'javascript:alert(1)');
      expect(effective).toEqual(loc);
    });

    it('keeps the current location when return_to is not a valid URL', () => {
      const loc = { href: `${origin}/login`, pathname: '/login', origin };
      expect(oauthLocationForLogin(loc, 'not-a-url')).toEqual(loc);
    });
  });

  it('oauthReturnToUrl hubs to plans when direct href uses a non-http(s) scheme', () => {
    expect(
      oauthReturnToUrl({
        href: 'javascript:alert(1)',
        pathname: 'alert(1)',
        origin
      })
    ).toBe(`${origin}/?_post_login=${encodeURIComponent('/plans')}`);
  });

  it('builds same-origin Google OAuth start URL when apiBase is empty', () => {
    const loc = { href: `${origin}/login`, pathname: '/login', origin };
    const url = buildGoogleOAuthStartUrl('', loc);
    expect(url).toBe(
      `/auth/google_oauth2?return_to=${encodeURIComponent(`${origin}/?_post_login=${encodeURIComponent('/plans')}`)}`
    );
  });

  it('oauthReturnToUrl tolerates missing location', () => {
    const result = oauthReturnToUrl(undefined);
    expect(result === '/plans' || result.includes('_post_login=')).toBe(true);
  });

  describe('locationLikeFromRouterUrl', () => {
    it('builds href and pathname from router target URL with query', () => {
      expect(locationLikeFromRouterUrl('/plans/123?tab=1', origin)).toEqual({
        href: `${origin}/plans/123?tab=1`,
        pathname: '/plans/123',
        origin
      });
    });
  });

  describe('loginReturnQueryForLocation', () => {
    it('returns empty query on /login', () => {
      expect(
        loginReturnQueryForLocation({
          href: `${origin}/login`,
          pathname: '/login',
          origin
        })
      ).toEqual({});
    });

    it('returns empty query on /login/ with trailing slash', () => {
      expect(
        loginReturnQueryForLocation({
          href: `${origin}/login/`,
          pathname: '/login/',
          origin
        })
      ).toEqual({});
    });

    it('returns _post_login hub for auth-required paths', () => {
      expect(
        loginReturnQueryForLocation({
          href: `${origin}/plans/123`,
          pathname: '/plans/123',
          origin
        })
      ).toEqual({
        return_to: `${origin}/?_post_login=${encodeURIComponent('/plans/123')}`
      });
    });

    it('returns direct URL for public paths', () => {
      const href = `${origin}/public-plans/results?planId=1`;
      expect(
        loginReturnQueryForLocation({
          href,
          pathname: '/public-plans/results',
          origin
        })
      ).toEqual({ return_to: href });
    });
  });

  describe('navigateTargetFromReturnTo', () => {
    it('resolves _post_login hub to internal path', () => {
      expect(
        navigateTargetFromReturnTo(
          `${origin}/?_post_login=${encodeURIComponent('/plans/123')}`,
          origin
        )
      ).toBe('/plans/123');
    });

    it('resolves direct same-origin URL to pathname and search', () => {
      expect(
        navigateTargetFromReturnTo(`${origin}/public-plans/results?planId=1`, origin)
      ).toBe('/public-plans/results?planId=1');
    });

    it('preserves hash fragment on direct same-origin URLs', () => {
      expect(
        navigateTargetFromReturnTo(`${origin}/plans/1#climate`, origin)
      ).toBe('/plans/1#climate');
    });

    it('returns null for cross-origin return_to', () => {
      expect(navigateTargetFromReturnTo('https://evil.example/phish', origin)).toBeNull();
    });

    it('returns null when return_to is missing', () => {
      expect(navigateTargetFromReturnTo(null, origin)).toBeNull();
    });
  });

  it('builds same-origin mock login URLs when apiBase is empty', () => {
    const loc = { href: `${origin}/login`, pathname: '/login', origin };
    expect(buildMockLoginUrl('', 'developer', loc)).toBe(
      `/auth/test/mock_login_as/developer?return_to=${encodeURIComponent(`${origin}/?_post_login=${encodeURIComponent('/plans')}`)}`
    );
    expect(buildMockLoginUrl('', 'farmer', loc)).toContain('/auth/test/mock_login_as/farmer?return_to=');
    expect(buildMockLoginUrl('', 'researcher', loc)).toContain(
      '/auth/test/mock_login_as/researcher?return_to='
    );
  });

  describe('shouldShowPublicPlanAutoSaveBanner', () => {
    it('returns true when hasPendingPublicPlanSave is true', () => {
      expect(shouldShowPublicPlanAutoSaveBanner(null, true)).toBe(true);
      expect(shouldShowPublicPlanAutoSaveBanner('https://agrr.net/', false)).toBe(false);
    });

    it('returns true for public-plans results return_to URLs', () => {
      expect(
        shouldShowPublicPlanAutoSaveBanner(
          'https://agrr.net/public-plans/results?planId=42',
          false
        )
      ).toBe(true);
      expect(
        shouldShowPublicPlanAutoSaveBanner('https://agrr.net/en/public-plans/results/', false)
      ).toBe(true);
    });

    it('returns false for unrelated or unsafe return_to values', () => {
      expect(shouldShowPublicPlanAutoSaveBanner('https://agrr.net/', false)).toBe(false);
      expect(shouldShowPublicPlanAutoSaveBanner('/plans', false)).toBe(false);
      expect(shouldShowPublicPlanAutoSaveBanner('javascript:alert(1)', false)).toBe(false);
      expect(shouldShowPublicPlanAutoSaveBanner('not-a-url', false)).toBe(false);
      expect(shouldShowPublicPlanAutoSaveBanner(null, false)).toBe(false);
      expect(shouldShowPublicPlanAutoSaveBanner(undefined, false)).toBe(false);
    });
  });

  describe('loginErrorMessageKey', () => {
    it('maps known OAuth login error codes to i18n keys', () => {
      expect(loginErrorMessageKey('oauth_denied')).toBe('auth.login.errors.oauth_denied');
      expect(loginErrorMessageKey('csrf_mismatch')).toBe('auth.login.errors.csrf_mismatch');
      expect(loginErrorMessageKey('token_exchange_failed')).toBe(
        'auth.login.errors.token_exchange_failed'
      );
      expect(loginErrorMessageKey('authentication_failed')).toBe(
        'auth.login.errors.authentication_failed'
      );
      expect(loginErrorMessageKey('oauth_not_configured')).toBe(
        'auth.login.errors.oauth_not_configured'
      );
    });

    it('returns null when error code is absent', () => {
      expect(loginErrorMessageKey(null)).toBeNull();
      expect(loginErrorMessageKey(undefined)).toBeNull();
      expect(loginErrorMessageKey('')).toBeNull();
    });

    it('falls back to unknown key for unrecognized codes', () => {
      expect(loginErrorMessageKey('unexpected')).toBe('auth.login.errors.unknown');
    });
  });
});
