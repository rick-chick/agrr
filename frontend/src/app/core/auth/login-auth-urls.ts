/** Rails `auth_test#mock_login_as` の user パラメータ（開発用のみ） */
export const DEV_MOCK_LOGIN_USERS = ['developer', 'farmer', 'researcher'] as const;
export type DevMockLoginUser = (typeof DEV_MOCK_LOGIN_USERS)[number];

/** OAuth 後に `/` で受け取り、クライアントルータで遷移する認証必須パス用クエリ */
export const POST_LOGIN_QUERY_PARAM = '_post_login';

/** ログイン起点で return_to が未指定のときのデフォルト着地先 */
export const DEFAULT_POST_LOGIN_PATH = '/plans';

const LOGIN_ERROR_I18N_KEYS: Record<string, string> = {
  oauth_denied: 'auth.login.errors.oauth_denied',
  csrf_mismatch: 'auth.login.errors.csrf_mismatch',
  token_exchange_failed: 'auth.login.errors.token_exchange_failed',
  authentication_failed: 'auth.login.errors.authentication_failed',
  oauth_not_configured: 'auth.login.errors.oauth_not_configured'
};

export function loginErrorMessageKey(errorCode: string | null | undefined): string | null {
  if (!errorCode) {
    return null;
  }
  return LOGIN_ERROR_I18N_KEYS[errorCode] ?? 'auth.login.errors.unknown';
}

export type LocationLike = Pick<Location, 'href' | 'pathname' | 'origin'>;

/** Angular Router の `state.url` から LocationLike を組み立てる（authGuard 等）。 */
export function locationLikeFromRouterUrl(
  targetUrl: string,
  origin: string
): LocationLike {
  const normalized = targetUrl.startsWith('/') ? targetUrl : `/${targetUrl}`;
  const pathname = normalized.split('?')[0]?.split('#')[0] ?? normalized;
  return {
    href: `${origin}${normalized}`,
    pathname,
    origin
  };
}

/** Keep in sync with `AUTH_REQUIRED_PREFIXES` in `crates/agrr-server/src/auth_return_to.rs`. */
const AUTH_REQUIRED_PREFIXES = [
  '/plans',
  '/farms',
  '/crops',
  '/fertilizes',
  '/pests',
  '/pesticides',
  '/agricultural_tasks',
  '/interaction_rules',
  '/api-keys'
] as const;

/** GCS SPA シェルミラーなしの認証必須パス（OAuth フルリダイレクト不可） */
export function requiresAuthForDirectLanding(pathname: string): boolean {
  let path = pathname;
  if (path.length > 1 && path.endsWith('/')) {
    path = path.slice(0, -1);
  }
  if (!path || path === '/') {
    return false;
  }
  return AUTH_REQUIRED_PREFIXES.some(
    (prefix) => path === prefix || path.startsWith(`${prefix}/`)
  );
}

function pathAndSearchFromLocation(location: LocationLike): string {
  try {
    const parsed = new URL(location.href);
    return `${parsed.pathname}${parsed.search}`;
  } catch {
    return location.pathname;
  }
}

function hubWithPostLogin(origin: string, pathAndSearch: string): string {
  const normalized = pathAndSearch.startsWith('/') ? pathAndSearch : `/${pathAndSearch}`;
  return `${origin}/?${POST_LOGIN_QUERY_PARAM}=${encodeURIComponent(normalized)}`;
}

function isHttpOrHttpsHref(href: string): boolean {
  try {
    const parsed = new URL(href);
    return parsed.protocol === 'http:' || parsed.protocol === 'https:';
  } catch {
    return false;
  }
}

/** ナビ等から渡された `return_to` クエリを OAuth 用 Location に反映（サーバー側でも許可リスト検証）。 */
export function oauthLocationForLogin(
  location: LocationLike,
  returnToParam: string | null | undefined
): LocationLike {
  if (!returnToParam) {
    return location;
  }
  try {
    const parsed = new URL(returnToParam);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
      return location;
    }
    return {
      href: returnToParam,
      pathname: parsed.pathname,
      origin: parsed.origin
    };
  } catch {
    return location;
  }
}

/**
 * OAuth / モックログイン完了後の戻り先。
 * - ログインページ・トップ開始 → `/?_post_login=/plans`
 * - 認証必須パス → `/?_post_login=...`（`/` のみ GCS 200、クライアント遷移）
 * - 公開フルページパス → その URL（ミラー対象）
 */
export function oauthReturnToUrl(location: LocationLike | undefined): string {
  if (!location?.pathname) {
    const fallbackOrigin =
      typeof globalThis !== 'undefined' && 'location' in globalThis
        ? (globalThis as Window & typeof globalThis).location.origin
        : '';
    return fallbackOrigin
      ? hubWithPostLogin(fallbackOrigin, DEFAULT_POST_LOGIN_PATH)
      : DEFAULT_POST_LOGIN_PATH;
  }
  let path = location.pathname;
  if (path.length > 1 && path.endsWith('/')) {
    path = path.slice(0, -1);
  }
  const onLoginPath = path === '/login' || path.endsWith('/login');
  if (onLoginPath || !path || path === '/') {
    return hubWithPostLogin(location.origin, DEFAULT_POST_LOGIN_PATH);
  }
  if (requiresAuthForDirectLanding(path)) {
    return hubWithPostLogin(location.origin, pathAndSearchFromLocation(location));
  }
  if (location.href && isHttpOrHttpsHref(location.href)) {
    return location.href;
  }
  return hubWithPostLogin(location.origin, DEFAULT_POST_LOGIN_PATH);
}

/** ログインリンク / authGuard リダイレクト用の `return_to` クエリ（ログインページ自身では付けない）。 */
export function loginReturnQueryForLocation(location: LocationLike): { return_to?: string } {
  let path = location.pathname;
  if (path.length > 1 && path.endsWith('/')) {
    path = path.slice(0, -1);
  }
  const onLogin = path === '/login' || path.endsWith('/login');
  if (onLogin) {
    return {};
  }
  return { return_to: oauthReturnToUrl(location) };
}

/** ログイン済み `/login?return_to=` 着地時のクライアント遷移先（同一オリジンのみ）。 */
export function navigateTargetFromReturnTo(returnTo: string | null, origin: string): string | null {
  if (!returnTo) {
    return null;
  }
  try {
    const parsed = new URL(returnTo);
    if (parsed.origin !== origin) {
      return null;
    }
    const postLogin = parsed.searchParams.get(POST_LOGIN_QUERY_PARAM);
    if (postLogin) {
      return postLogin.startsWith('/') ? postLogin : `/${postLogin}`;
    }
    return `${parsed.pathname}${parsed.search}${parsed.hash}`;
  } catch {
    return null;
  }
}

/** `POST /auth/google_oauth2`（案 A・locale なし）。return_to はサーバー側で許可リスト検証。 */
export function buildGoogleOAuthStartUrl(apiBase: string, location: LocationLike): string {
  const returnTo = encodeURIComponent(oauthReturnToUrl(location));
  const base = apiBase.replace(/\/$/, '');
  return `${base}/auth/google_oauth2?return_to=${returnTo}`;
}

export function buildMockLoginUrl(
  apiBase: string,
  user: DevMockLoginUser,
  location: LocationLike
): string {
  const returnTo = encodeURIComponent(oauthReturnToUrl(location));
  return `${apiBase}/auth/test/mock_login_as/${user}?return_to=${returnTo}`;
}

export function shouldShowPublicPlanAutoSaveBanner(
  returnTo: string | null | undefined,
  hasPendingPublicPlanSave: boolean
): boolean {
  if (hasPendingPublicPlanSave) {
    return true;
  }
  if (!returnTo) {
    return false;
  }
  try {
    const parsed = new URL(returnTo);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
      return false;
    }
    const path = parsed.pathname.replace(/\/+$/, '') || '/';
    return path === '/public-plans/results' || path.endsWith('/public-plans/results');
  } catch {
    return false;
  }
}
