import { describe, expect, it } from 'vitest';

import { emailLocalPart } from './email-local-part';

describe('emailLocalPart', () => {
  it('returns null for null, undefined, empty, or whitespace-only', () => {
    expect(emailLocalPart(null)).toBeNull();
    expect(emailLocalPart(undefined)).toBeNull();
    expect(emailLocalPart('')).toBeNull();
    expect(emailLocalPart('   ')).toBeNull();
  });

  it('extracts local part from a normal address', () => {
    expect(emailLocalPart('farmer@example.com')).toBe('farmer');
  });

  it('trims surrounding whitespace before parsing', () => {
    expect(emailLocalPart('  alice.smith+1@example.co.jp  ')).toBe('alice.smith+1');
  });

  it('uses text before the first @ when multiple @ signs appear', () => {
    expect(emailLocalPart('a@b@c.com')).toBe('a');
  });

  it('returns null when @ is missing or at an invalid position', () => {
    expect(emailLocalPart('no-at-sign')).toBeNull();
    expect(emailLocalPart('@domain.com')).toBeNull();
    expect(emailLocalPart('user@')).toBeNull();
  });
});