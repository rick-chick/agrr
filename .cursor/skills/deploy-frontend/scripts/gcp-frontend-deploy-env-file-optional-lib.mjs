/**
 * Contract checks for optional .env.gcp.frontend when CI passes PROJECT_ID / BUCKET_NAME / API_BASE_URL.
 */

const LOAD_SECTION_START = '# Load environment file';
const LOAD_SECTION_END = '# Ensure required variables are present';

/**
 * @param {string} deployScript
 * @returns {string}
 */
function extractEnvLoadSection(deployScript) {
  const start = deployScript.indexOf(LOAD_SECTION_START);
  const end = deployScript.indexOf(LOAD_SECTION_END, start);
  if (start < 0 || end < 0) {
    return '';
  }
  return deployScript.slice(start, end);
}

/**
 * @param {string} deployScript
 * @returns {{ ok: boolean; errors: string[] }}
 */
export function verifyEnvFileOptionalContract(deployScript) {
  const errors = [];
  const section = extractEnvLoadSection(deployScript);

  if (!section) {
    errors.push('deploy script must contain env load section markers');
    return { ok: false, errors };
  }

  if (!section.includes('if [ -f "$ENV_FILE" ]')) {
    errors.push('deploy script must source ENV_FILE only when the file exists');
  }

  if (/if\s+\[\s+!\s+-f\s+"\$ENV_FILE"\s+\];\s+then\s*\n\s*die/m.test(section)) {
    errors.push('deploy script must not unconditionally die when ENV_FILE is missing');
  }

  if (!section.includes('. "$ENV_FILE"')) {
    errors.push('deploy script must source ENV_FILE when present');
  }

  if (!section.includes('Create it or pass required env vars')) {
    errors.push(
      'deploy script must die with clear message when ENV_FILE missing and required vars unset',
    );
  }

  for (const name of ['PROJECT_ID', 'BUCKET_NAME', 'API_BASE_URL']) {
    if (!section.includes(`-z "\${${name}:-}"`)) {
      errors.push(
        `deploy script must check ${name} is non-empty when ENV_FILE is absent (CI path)`,
      );
    }
  }

  for (const name of ['PROJECT_ID', 'BUCKET_NAME', 'API_BASE_URL']) {
    if (!deployScript.includes(`: "\${${name}:?`)) {
      errors.push(`deploy script must keep : "\${${name}:?..." guard after env load`);
    }
  }

  return { ok: errors.length === 0, errors };
}