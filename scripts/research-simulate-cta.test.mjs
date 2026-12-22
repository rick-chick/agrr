import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

import {
  MOBILE_BREAKPOINT_PX,
  RESEARCH_CROPS,
  buildMobileCtaCopy,
  buildPublicPlanHref,
  buildEntryScheduleHref,
  buildEntryScheduleMobileCtaCopy,
  buildEntryScheduleSidebarCtaCopy,
  buildResearchCtaInlineBypassScript,
  isResearchCtaTargetPage,
  buildSidebarCtaCopy,
  cropSlugFromResearchPath,
  isEnglishResearchPath,
  isResearchEntrySchedulePage,
  isResearchRequirementsPage,
  listAllResearchCtaHtmlPaths,
  listResearchEntryScheduleHtmlPaths,
  listResearchRequirementsHtmlPaths,
  pageTypeFromResearchPath,
  verifyAllResearchRequirementsCtaScripts
} from './research-simulate-cta-lib.mjs';

const RESEARCH_DIR = join(process.cwd(), 'public', 'research');

describe('isResearchEntrySchedulePage', () => {
  it('matches npk and major pests paths', () => {
    assert.equal(
      isResearchEntrySchedulePage(
        '/research/research_reports/tomato/02_nutrition/npk_absorption.html'
      ),
      true
    );
    assert.equal(
      isResearchEntrySchedulePage(
        '/research/en/research_reports/tomato/03_pest_disease/major_pests.html'
      ),
      true
    );
    assert.equal(isResearchEntrySchedulePage('/research/'), false);
  });
});

describe('buildEntryScheduleHref', () => {
  it('throws when crop slug is unknown', () => {
    assert.throws(
      () => buildEntryScheduleHref('not_a_crop', { utmMedium: 'npk_sidebar' }),
      /missing entry schedule crop id/
    );
  });

  it('builds crop entry-schedule URL with utm', () => {
    const href = buildEntryScheduleHref('tomato', { utmMedium: 'npk_sidebar' });
    assert.match(href, /^\/entry-schedule\/crop\/1\?/);
    assert.match(href, /utm_medium=npk_sidebar/);
  });
});

describe('buildEntryScheduleMobileCtaCopy', () => {
  it('builds EN mobile label for tomato', () => {
    const copy = buildEntryScheduleMobileCtaCopy('en', 'tomato');
    assert.match(copy.label, /Tomato/);
    assert.equal(copy.button, 'View guide →');
  });
});

describe('buildEntryScheduleSidebarCtaCopy', () => {
  it('builds JA npk copy', () => {
    const copy = buildEntryScheduleSidebarCtaCopy('ja', 'tomato', 'npk');
    assert.equal(copy.title, '栽培時期の目安');
    assert.match(copy.body, /トマト/);
  });
});

describe('isResearchRequirementsPage', () => {
  it('matches temperature and gdd requirement paths', () => {
    assert.equal(
      isResearchRequirementsPage(
        '/research/research_reports/tomato/01_environmental_requirements/temperature_requirements.html'
      ),
      true
    );
    assert.equal(
      isResearchRequirementsPage(
        '/research/en/research_reports/tomato/01_environmental_requirements/gdd_requirements.html'
      ),
      true
    );
    assert.equal(isResearchRequirementsPage('/research/'), false);
  });
});

describe('cropSlugFromResearchPath', () => {
  it('extracts crop slug from JA and EN paths', () => {
    assert.equal(
      cropSlugFromResearchPath(
        '/research/research_reports/tomato/01_environmental_requirements/temperature_requirements.html'
      ),
      'tomato'
    );
    assert.equal(
      cropSlugFromResearchPath(
        '/research/en/research_reports/bell_pepper/01_environmental_requirements/gdd_requirements.html'
      ),
      'bell_pepper'
    );
  });
});

describe('buildResearchCtaInlineBypassScript', () => {
  it('includes capture-phase stopImmediatePropagation for public-plans links', () => {
    const script = buildResearchCtaInlineBypassScript();
    assert.match(script, /stopImmediatePropagation/);
    assert.match(script, /\/public-plans\/new/);
    assert.match(script, /\/entry-schedule\/crop\//);
    assert.match(script, /agrr-research-sidebar-cta/);
    assert.match(script, /agrr-gdd-simulate-cta/);
  });
});

describe('buildPublicPlanHref', () => {
  it('includes crop query param for primary CTA links', () => {
    const href = buildPublicPlanHref('tomato', { utmMedium: 'temp_sidebar' });
    assert.match(href, /^\/public-plans\/new\?/);
    assert.match(href, /crop=tomato/);
    assert.match(href, /utm_medium=temp_sidebar/);
  });
});

describe('buildSidebarCtaCopy', () => {
  it('builds JA temperature copy with regional title', () => {
    const copy = buildSidebarCtaCopy('ja', 'tomato', 'temperature');
    assert.equal(copy.title, 'あなたの地域で試す');
    assert.match(copy.body, /トマト/);
    assert.equal(copy.button, 'シミュレート →');
  });

  it('builds EN gdd copy', () => {
    const copy = buildSidebarCtaCopy('en', 'tomato', 'gdd');
    assert.equal(copy.title, 'Try it in your region');
    assert.match(copy.body, /Simulate Tomato GDD/);
    assert.equal(copy.button, 'Simulate →');
  });

  it('covers all research crops in both locales and page types', () => {
    for (const crop of RESEARCH_CROPS) {
      assert.doesNotThrow(() => buildSidebarCtaCopy('ja', crop, 'temperature'));
      assert.doesNotThrow(() => buildSidebarCtaCopy('en', crop, 'gdd'));
      assert.doesNotThrow(() => buildMobileCtaCopy('ja', crop));
      assert.doesNotThrow(() => buildMobileCtaCopy('en', crop));
    }
  });
});

describe('isResearchCtaTargetPage', () => {
  it('is true for requirement and entry-schedule paths', () => {
    assert.equal(
      isResearchCtaTargetPage(
        '/research/research_reports/tomato/02_nutrition/npk_absorption.html'
      ),
      true
    );
    assert.equal(
      isResearchCtaTargetPage(
        '/research/research_reports/tomato/01_environmental_requirements/gdd_requirements.html'
      ),
      true
    );
    assert.equal(isResearchCtaTargetPage('/research/index.html'), false);
  });
});

describe('pageTypeFromResearchPath', () => {
  it('detects npk and pest entry-schedule pages', () => {
    assert.equal(
      pageTypeFromResearchPath(
        '/research/research_reports/tomato/02_nutrition/npk_absorption.html'
      ),
      'npk'
    );
    assert.equal(
      pageTypeFromResearchPath(
        '/research/en/research_reports/tomato/03_pest_disease/major_pests.html'
      ),
      'pests'
    );
  });

  it('detects temperature vs gdd pages', () => {
    assert.equal(
      pageTypeFromResearchPath(
        '/research/research_reports/tomato/01_environmental_requirements/temperature_requirements.html'
      ),
      'temperature'
    );
    assert.equal(
      pageTypeFromResearchPath(
        '/research/en/research_reports/tomato/01_environmental_requirements/gdd_requirements.html'
      ),
      'gdd'
    );
  });
});

describe('isEnglishResearchPath', () => {
  it('detects EN locale prefix', () => {
    assert.equal(
      isEnglishResearchPath(
        '/research/en/research_reports/tomato/01_environmental_requirements/gdd_requirements.html'
      ),
      true
    );
    assert.equal(
      isEnglishResearchPath(
        '/research/research_reports/tomato/01_environmental_requirements/gdd_requirements.html'
      ),
      false
    );
  });
});

describe('listAllResearchCtaHtmlPaths', () => {
  it('lists all HTML pages with research CTA script marker', () => {
    const paths = listAllResearchCtaHtmlPaths(RESEARCH_DIR);
    assert.ok(paths.length >= 122);
    assert.ok(paths.includes('404.html'));
    assert.ok(
      paths.includes(
        'research_reports/tomato/01_environmental_requirements/temperature_requirements.html'
      )
    );
  });
});

describe('listResearchEntryScheduleHtmlPaths', () => {
  it('lists all 60 npk and major_pests pages (15 crops x JA/EN x 2 types)', () => {
    const paths = listResearchEntryScheduleHtmlPaths(RESEARCH_DIR);
    assert.equal(paths.length, 60);
    assert.ok(
      paths.includes(
        'research_reports/tomato/02_nutrition/npk_absorption.html'
      )
    );
    assert.ok(
      paths.includes(
        'en/research_reports/tomato/03_pest_disease/major_pests.html'
      )
    );
  });
});

describe('listResearchRequirementsHtmlPaths', () => {
  it('lists all 60 temperature and gdd requirement pages (15 crops x JA/EN x 2 types)', () => {
    const paths = listResearchRequirementsHtmlPaths(RESEARCH_DIR);
    assert.equal(paths.length, 60);
    assert.ok(
      paths.includes(
        'research_reports/tomato/01_environmental_requirements/temperature_requirements.html'
      )
    );
    assert.ok(
      paths.includes(
        'en/research_reports/tomato/01_environmental_requirements/gdd_requirements.html'
      )
    );
  });
});

describe('sticky CTA breakpoint', () => {
  it('keeps the sticky bar visible until the doc aside appears at 1280px', () => {
    assert.equal(MOBILE_BREAKPOINT_PX, 1280);
    const asset = readFileSync(
      join(RESEARCH_DIR, 'assets', 'agrr-gdd-simulate-cta.js'),
      'utf8'
    );
    assert.match(asset, /var MOBILE_BREAKPOINT_PX = 1280;/);
    assert.match(asset, /\(MOBILE_BREAKPOINT_PX - 1\)/);
    assert.doesNotMatch(asset, /MOBILE_BREAKPOINT_PX = 960/);
  });
});

describe('research requirements pages', () => {
  it('inject script and runtime asset include sticky/mobile CTA classes and crop param', () => {
    const failures = verifyAllResearchRequirementsCtaScripts(RESEARCH_DIR);
    assert.deepEqual(
      failures,
      [],
      failures.map((f) => `${f.path}: ${f.errors.join(', ')}`).join('\n')
    );
  });
});
