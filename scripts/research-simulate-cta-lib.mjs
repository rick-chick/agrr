import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';

import { RESEARCH_CROPS } from './verify-research-temperature-cta-lib.mjs';

export { RESEARCH_CROPS };

export const RESEARCH_CTA_SCRIPT_MARKER_START = '<!-- agrr-research-cta:start -->';
export const RESEARCH_CTA_SCRIPT_MARKER_END = '<!-- agrr-research-cta:end -->';
export const RESEARCH_CTA_SCRIPT_PATH = '/research/assets/agrr-gdd-simulate-cta.js';

export const SIDEBAR_CTA_CLASS = 'agrr-research-sidebar-cta';
export const MOBILE_CTA_CLASS = 'agrr-research-mobile-cta';
/** Sticky bar covers widths where VitePress hides `.VPDoc .aside` (`min-width: 1280px`). */
export const MOBILE_BREAKPOINT_PX = 1280;
/** VitePress static build mounts doc outline in `.VPDocAside` (not `.VPSidebar`). */
export const DESKTOP_CTA_MOUNT_SELECTOR = '.VPDocAside';

/** Synced with frontend/src/app/core/seo/entry-schedule-prerender-catalog.json cropIds */
export const ENTRY_SCHEDULE_CROP_IDS = {
  tomato: 1,
  potato: 2,
  onion: 3,
  cabbage: 4,
  carrot: 5,
  lettuce: 6,
  spinach: 7,
  eggplant: 8,
  cucumber: 9,
  bell_pepper: 10,
  radish: 11,
  broccoli: 12,
  chinese_cabbage: 13,
  corn: 14,
  pumpkin: 15
};

export const CROP_LABELS = {
  tomato: { ja: 'トマト', en: 'Tomato' },
  potato: { ja: 'じゃがいも', en: 'Potato' },
  bell_pepper: { ja: 'ピーマン', en: 'Bell pepper' },
  eggplant: { ja: 'ナス', en: 'Eggplant' },
  cucumber: { ja: 'キュウリ', en: 'Cucumber' },
  pumpkin: { ja: 'かぼちゃ', en: 'Pumpkin' },
  carrot: { ja: '人参', en: 'Carrot' },
  radish: { ja: '大根', en: 'Radish' },
  onion: { ja: '玉ねぎ', en: 'Onion' },
  cabbage: { ja: 'キャベツ', en: 'Cabbage' },
  broccoli: { ja: 'ブロッコリー', en: 'Broccoli' },
  chinese_cabbage: { ja: '白菜', en: 'Chinese cabbage' },
  lettuce: { ja: 'レタス', en: 'Lettuce' },
  spinach: { ja: 'ほうれん草', en: 'Spinach' },
  corn: { ja: 'トウモロコシ', en: 'Corn' }
};

function walkFiles(dir, matcher) {
  const results = [];
  for (const entry of readdirSync(dir)) {
    const fullPath = join(dir, entry);
    const stat = statSync(fullPath);
    if (stat.isDirectory()) {
      results.push(...walkFiles(fullPath, matcher));
      continue;
    }
    if (matcher(fullPath)) {
      results.push(fullPath);
    }
  }
  return results;
}

export function isResearchRequirementsPage(pathname) {
  return /\/(gdd_requirements|temperature_requirements)(\.html)?$/.test(pathname);
}

export function isResearchEntrySchedulePage(pathname) {
  return /\/(npk_absorption|major_pests)(\.html)?$/.test(pathname);
}

export function isResearchCtaTargetPage(pathname) {
  return isResearchRequirementsPage(pathname) || isResearchEntrySchedulePage(pathname);
}

export function cropSlugFromResearchPath(pathname) {
  const match = pathname.match(/research_reports\/([^/]+)\//);
  return match ? match[1] : null;
}

export function isEnglishResearchPath(pathname) {
  return /\/research\/en\//.test(pathname);
}

export function pageTypeFromResearchPath(pathname) {
  if (/\/temperature_requirements/.test(pathname)) {
    return 'temperature';
  }
  if (/\/gdd_requirements/.test(pathname)) {
    return 'gdd';
  }
  if (/\/npk_absorption/.test(pathname)) {
    return 'npk';
  }
  if (/\/major_pests/.test(pathname)) {
    return 'pests';
  }
  return null;
}

export function buildEntryScheduleHref(slug, { utmMedium } = {}) {
  const cropId = ENTRY_SCHEDULE_CROP_IDS[slug];
  if (!cropId) {
    throw new Error(`missing entry schedule crop id for ${slug}`);
  }
  const params = new URLSearchParams();
  if (utmMedium) {
    params.set('utm_source', 'research');
    params.set('utm_medium', utmMedium);
    params.set('utm_content', slug);
  }
  const query = params.toString();
  return query
    ? `/entry-schedule/crop/${cropId}?${query}`
    : `/entry-schedule/crop/${cropId}`;
}

export function buildPublicPlanHref(slug, { utmMedium } = {}) {
  const params = new URLSearchParams();
  params.set('crop', slug);
  if (utmMedium) {
    params.set('utm_source', 'research');
    params.set('utm_medium', utmMedium);
    params.set('utm_content', slug);
  }
  return `/public-plans/new?${params.toString()}`;
}

export function buildEntryScheduleSidebarCtaCopy(lang, slug, pageType) {
  const labels = CROP_LABELS[slug];
  if (!labels) {
    throw new Error(`missing crop labels for ${slug}`);
  }
  const cropLabel = lang === 'en' ? labels.en : labels.ja;
  const title = lang === 'en' ? 'Seasonal crop guide' : '栽培時期の目安';
  const body =
    pageType === 'npk'
      ? lang === 'en'
        ? `See a field-ready timeline for ${cropLabel} nutrients and tasks — no wait.`
        : `${cropLabel}の栄養と作業の目安を、待ち時間なくすぐ確認できます。`
      : lang === 'en'
        ? `Browse ${cropLabel} pest risks and seasonal tasks instantly.`
        : `${cropLabel}の病害虫と季節作業を、すぐに閲覧できます。`;
  const button = lang === 'en' ? 'View guide →' : '栽培ガイドを見る →';
  return { title, body, button };
}

export function buildEntryScheduleMobileCtaCopy(lang, slug) {
  const labels = CROP_LABELS[slug];
  if (!labels) {
    throw new Error(`missing crop labels for ${slug}`);
  }
  const cropLabel = lang === 'en' ? labels.en : labels.ja;
  return {
    label:
      lang === 'en'
        ? `${cropLabel} seasonal guide (instant)`
        : `${cropLabel}の栽培時期ガイド（すぐ見る）`,
    button: lang === 'en' ? 'View guide →' : 'ガイドを見る →'
  };
}

export function buildSidebarCtaCopy(lang, slug, pageType) {
  const labels = CROP_LABELS[slug];
  if (!labels) {
    throw new Error(`missing crop labels for ${slug}`);
  }

  const cropLabel = lang === 'en' ? labels.en : labels.ja;
  const title = lang === 'en' ? 'Try it in your region' : 'あなたの地域で試す';
  const body =
    pageType === 'temperature'
      ? lang === 'en'
        ? `See how ${cropLabel} temperature requirements apply to your local weather.`
        : `${cropLabel}の温度要件を、お住まいの地域の気象データに当てはめて確認できます。`
      : lang === 'en'
        ? `Simulate ${cropLabel} GDD with weather in your region.`
        : `${cropLabel}のGDDを、あなたの地域の気象でシミュレーションできます。`;
  const button = lang === 'en' ? 'Simulate →' : 'シミュレート →';

  return { title, body, button };
}

export function buildMobileCtaCopy(lang, slug) {
  const labels = CROP_LABELS[slug];
  if (!labels) {
    throw new Error(`missing crop labels for ${slug}`);
  }

  const cropLabel = lang === 'en' ? labels.en : labels.ja;
  const label =
    lang === 'en' ? `Try ${cropLabel} in your region` : `${cropLabel}をあなたの地域で試す`;
  const button = lang === 'en' ? 'Simulate →' : 'シミュレート →';

  return { label, button };
}

/** Inline capture handler: HTML is no-cache on GCS; bypasses stale immutable JS + VitePress router. */
export function buildResearchCtaInlineBypassScript() {
  return `<script>
(function(){var s='.agrr-research-sidebar-cta a,.agrr-research-mobile-cta a,.agrr-gdd-simulate-cta a';document.addEventListener('click',function(e){if(e.defaultPrevented||e.button!==0||e.metaKey||e.ctrlKey||e.shiftKey||e.altKey)return;var a=e.target.closest('a');if(!a||!a.matches(s))return;var h=a.getAttribute('href')||'';if(h.indexOf('/public-plans/new')===-1&&h.indexOf('agrr.net/public-plans/new')===-1&&h.indexOf('/entry-schedule/crop/')===-1)return;e.preventDefault();e.stopImmediatePropagation();window.open(a.href,'_blank','noopener,noreferrer');},true);})();
</script>`;
}

export function buildResearchCtaScriptSnippet(scriptPath = RESEARCH_CTA_SCRIPT_PATH) {
  return `${RESEARCH_CTA_SCRIPT_MARKER_START}
${buildResearchCtaInlineBypassScript()}
<script defer src="${scriptPath}"></script>
${RESEARCH_CTA_SCRIPT_MARKER_END}`;
}

export function listAllResearchCtaHtmlPaths(researchDir) {
  return walkFiles(researchDir, (fullPath) => fullPath.endsWith('.html'))
    .filter((fullPath) =>
      readFileSync(fullPath, 'utf8').includes(RESEARCH_CTA_SCRIPT_MARKER_START)
    )
    .map((fullPath) => fullPath.slice(researchDir.length + 1).split('\\').join('/'))
    .sort();
}

export function listResearchEntryScheduleHtmlPaths(researchDir) {
  return walkFiles(researchDir, (fullPath) =>
    /(npk_absorption|major_pests)\.html$/.test(fullPath)
  )
    .map((fullPath) => fullPath.slice(researchDir.length + 1).split('\\').join('/'))
    .sort();
}

export function listResearchRequirementsHtmlPaths(researchDir) {
  return walkFiles(researchDir, (fullPath) =>
    /(temperature|gdd)_requirements\.html$/.test(fullPath)
  )
    .map((fullPath) => fullPath.slice(researchDir.length + 1).split('\\').join('/'))
    .sort();
}

export function verifyResearchCtaScriptInContent(content) {
  const errors = [];
  if (!content.includes(RESEARCH_CTA_SCRIPT_MARKER_START)) {
    errors.push('missing research CTA script marker');
  }
  if (!content.includes(RESEARCH_CTA_SCRIPT_PATH)) {
    errors.push('missing research CTA script path');
  }
  if (!content.includes('stopImmediatePropagation')) {
    errors.push('missing inline CTA navigation bypass script');
  }
  return errors;
}

export function verifyResearchCtaAsset(assetContent) {
  const errors = [];
  for (const className of [SIDEBAR_CTA_CLASS, MOBILE_CTA_CLASS]) {
    if (!assetContent.includes(className)) {
      errors.push(`missing ${className} in asset`);
    }
  }
  if (!assetContent.includes('crop=')) {
    errors.push('missing crop query param builder');
  }
  if (!assetContent.includes(DESKTOP_CTA_MOUNT_SELECTOR.slice(1))) {
    errors.push(`missing ${DESKTOP_CTA_MOUNT_SELECTOR} selector`);
  }
  if (!assetContent.includes(String(MOBILE_BREAKPOINT_PX))) {
    errors.push('missing mobile breakpoint');
  }
  if (!assetContent.includes('(MOBILE_BREAKPOINT_PX - 1)')) {
    errors.push(
      'sticky mobile CTA must use max-width (MOBILE_BREAKPOINT_PX - 1) to match VitePress doc aside at 1280px'
    );
  }
  if (assetContent.includes('MOBILE_BREAKPOINT_PX = 960')) {
    errors.push(
      'must not use 960px sticky breakpoint (leaves 960–1279px viewports without sidebar or sticky CTA)'
    );
  }
  if (!assetContent.includes('temperature_requirements')) {
    errors.push('missing temperature_requirements page support');
  }
  if (!assetContent.includes('npk_absorption')) {
    errors.push('missing npk_absorption page support');
  }
  if (!assetContent.includes('major_pests')) {
    errors.push('missing major_pests page support');
  }
  if (!assetContent.includes('/entry-schedule/crop/')) {
    errors.push('missing entry-schedule crop link builder');
  }
  if (!assetContent.includes('data-cta-key')) {
    errors.push('missing data-cta-key for SPA navigation CTA refresh');
  }
  if (!assetContent.includes('target="_blank"')) {
    errors.push('missing target="_blank" on sidebar/mobile CTA links');
  }
  if (assetContent.includes('attachPublicPlanNavigation')) {
    errors.push('still contains attachPublicPlanNavigation (stale pre-#484 asset)');
  }
  if (!assetContent.includes('/api/v1/daemon/wakeup')) {
    errors.push('missing daemon wakeup fetch');
  }
  return errors;
}

export function verifyAllResearchRequirementsCtaScripts(researchDir) {
  const failures = [];
  const assetPath = join(researchDir, 'assets', 'agrr-gdd-simulate-cta.js');
  const assetErrors = verifyResearchCtaAsset(readFileSync(assetPath, 'utf8'));
  if (assetErrors.length > 0) {
    failures.push({ path: 'assets/agrr-gdd-simulate-cta.js', errors: assetErrors });
  }

  for (const relativePath of listAllResearchCtaHtmlPaths(researchDir)) {
    const content = readFileSync(join(researchDir, relativePath), 'utf8');
    const errors = verifyResearchCtaScriptInContent(content);
    if (errors.length > 0) {
      failures.push({ path: relativePath, errors });
    }
  }

  return failures;
}
