/** Hero block on `/` (HomeComponent). */
export const HOME_INDEX_HERO_I18N_KEYS = {
  title: 'home.index.hero.title',
  subtitleHtml: 'home.index.hero.subtitle_html',
  ctaScrollDemo: 'home.index.hero.cta_scroll_demo',
  ctaEntrySchedule: 'home.index.hero.cta_entry_schedule',
  ctaFooterLink: 'home.index.hero.cta_footer_link'
} as const;

/** Features section headings (HomeComponent). */
export const HOME_INDEX_FEATURES_HEADING_I18N_KEYS = {
  title: 'home.index.features.title',
  subtitle: 'home.index.features.subtitle'
} as const;

/** Demo section chrome strings (HomeDemoSectionComponent). */
export const HOME_INDEX_DEMO_UI_I18N_KEYS = {
  hintsAria: 'home.index.demo.hints_aria',
  ctaCreate: 'home.index.demo.cta_create',
  loadingGantt: 'home.index.demo.loading_gantt'
} as const;

export const HOME_DEMO_HINT_I18N_KEYS = [
  'home.index.demo.hints.drag',
  'home.index.demo.hints.tap',
  'home.index.demo.hints.add'
] as const;

export const HOME_INDEX_ACCOUNT_I18N_KEYS = {
  title: 'home.index.account.title',
  lead: 'home.index.account.lead',
  cta: 'home.index.account.cta',
  ctaLoggedIn: 'home.index.account.cta_logged_in'
} as const;

export const HOME_INDEX_ACCOUNT_BENEFITS = [
  {
    icon: '🌾',
    titleKey: 'home.index.account.benefits.farms.title',
    descKey: 'home.index.account.benefits.farms.description'
  },
  {
    icon: '📋',
    titleKey: 'home.index.account.benefits.work.title',
    descKey: 'home.index.account.benefits.work.description'
  },
  {
    icon: '🌦️',
    titleKey: 'home.index.account.benefits.reschedule.title',
    descKey: 'home.index.account.benefits.reschedule.description'
  }
] as const;

export const HOME_INDEX_FEATURES = [
  {
    icon: '📈',
    titleKey: 'home.index.features.growth_prediction.title',
    descKey: 'home.index.features.growth_prediction.description'
  },
  {
    icon: '🌤️',
    titleKey: 'home.index.features.weather.title',
    descKey: 'home.index.features.weather.description'
  },
  {
    icon: '📊',
    titleKey: 'home.index.features.optimization.title',
    descKey: 'home.index.features.optimization.description'
  }
] as const;

/** All `home.index` keys referenced by home route components; used by locale catalog spec. */
export const HOME_INDEX_CATALOG_KEYS = [
  ...Object.values(HOME_INDEX_HERO_I18N_KEYS),
  ...Object.values(HOME_INDEX_DEMO_UI_I18N_KEYS),
  ...HOME_DEMO_HINT_I18N_KEYS,
  ...Object.values(HOME_INDEX_FEATURES_HEADING_I18N_KEYS),
  ...HOME_INDEX_FEATURES.flatMap((feature) => [feature.titleKey, feature.descKey]),
  ...Object.values(HOME_INDEX_ACCOUNT_I18N_KEYS),
  ...HOME_INDEX_ACCOUNT_BENEFITS.flatMap((benefit) => [benefit.titleKey, benefit.descKey])
] as const;
