export type InAppBrowserKind =
  | 'line'
  | 'instagram'
  | 'facebook'
  | 'twitter'
  | 'tiktok'
  | 'android_webview';

/**
 * SNS アプリ内ブラウザ（Google OAuth が拒否されうる WebView）を検知する。
 * 通常ブラウザでは null。
 */
export function detectInAppBrowser(userAgent: string): InAppBrowserKind | null {
  const ua = userAgent.trim();
  if (!ua) {
    return null;
  }

  if (/Line\//i.test(ua)) {
    return 'line';
  }
  if (/Instagram/i.test(ua)) {
    return 'instagram';
  }
  if (/FBAN|FBAV|FB_IAB/i.test(ua)) {
    return 'facebook';
  }
  if (/Twitter/i.test(ua)) {
    return 'twitter';
  }
  if (/TikTok/i.test(ua)) {
    return 'tiktok';
  }
  if (/; wv\)/i.test(ua)) {
    return 'android_webview';
  }

  return null;
}