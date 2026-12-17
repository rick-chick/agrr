import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { test } from 'node:test';

import { verifyEnvFileOptionalContract } from './gcp-frontend-deploy-env-file-optional-lib.mjs';

const REPO_ROOT = join(fileURLToPath(new URL('.', import.meta.url)), '../../../..');

test('gcp-frontend-deploy.sh allows CI env vars without .env.gcp.frontend file', () => {
  const deployScript = readFileSync(
    join(REPO_ROOT, '.cursor/skills/deploy-frontend/scripts/gcp-frontend-deploy.sh'),
    'utf8',
  );
  const result = verifyEnvFileOptionalContract(deployScript);
  assert.equal(result.ok, true, result.errors.join('\n'));
});