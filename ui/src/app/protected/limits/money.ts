const MILLION = 1_000_000;

/** Writes millionths of a dollar with a decimal comma and at least two decimals. */
export function toDollars(micros: number): string {
  const decimals = String(micros % MILLION).padStart(6, '0');
  return `${Math.floor(micros / MILLION)},${decimals.slice(0, 2)}${decimals.slice(2).replace(/0+$/, '')}`;
}

/** Reads what `toDollars` writes. A point is refused, because it could mean thousands. */
export function toMicros(text: string): number | null {
  const parts = /^(\d{1,5})(?:,(\d{1,6}))?$/.exec(text.trim());
  if (!parts) return null;
  return Number(parts[1]) * MILLION + Number((parts[2] ?? '').padEnd(6, '0'));
}
