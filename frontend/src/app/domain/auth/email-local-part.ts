/** Local part of an email before the first `@`, or null when not parseable. */
export function emailLocalPart(email: string | null | undefined): string | null {
  if (email == null) return null;
  const trimmed = email.trim();
  if (trimmed.length === 0) return null;
  const at = trimmed.indexOf('@');
  if (at <= 0 || at === trimmed.length - 1) return null;
  return trimmed.slice(0, at);
}