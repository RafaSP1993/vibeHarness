import type { Statistics } from '../generated/Statistics';

/** A day with what was spent in each provider. */
export interface Day {
  day: string;
  total: number;
  /** In the fixed order of the providers. Without the ones that cost nothing. */
  parts: { provider: string; cost: number }[];
}

/** The last days until `today`, like `2026-12-28`, from the oldest one. */
export function lastDays(count: number, today: Date): string[] {
  return Array.from({ length: count }, (_, index) => {
    const back = count - 1 - index;
    // The day changes at midnight of this computer. At noon, no clock change moves it.
    const day = new Date(today.getFullYear(), today.getMonth(), today.getDate() - back, 12);
    const two = (value: number) => String(value).padStart(2, '0');
    return `${day.getFullYear()}-${two(day.getMonth() + 1)}-${two(day.getDate())}`;
  });
}

/** Every day, also the ones without calls. */
export function byDay(days: string[], { models, days: used }: Statistics): Day[] {
  const providers = new Map(models.map((model) => [model.id, model.provider]));
  return days.map((day) => {
    const costs = new Map<string, number>();
    for (const one of used) {
      if (one.day !== day || one.cost === 0) continue;
      const provider = providers.get(one.model_id) ?? '';
      costs.set(provider, (costs.get(provider) ?? 0) + one.cost);
    }
    const parts = [...costs].map(([provider, cost]) => ({ provider, cost }));
    parts.sort((a, b) => a.provider.localeCompare(b.provider));
    return { day, total: parts.reduce((sum, part) => sum + part.cost, 0), parts };
  });
}

/** The first of 1, 2, 5, 10, 20… that is not smaller. */
export function roundTop(value: number): number {
  if (value <= 0) return 1;
  const power = 10 ** Math.floor(Math.log10(value));
  const step = [1, 2, 5, 10].find((one) => one * power >= value) ?? 10;
  return step * power;
}
