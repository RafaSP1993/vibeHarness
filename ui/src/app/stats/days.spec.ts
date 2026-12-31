import { byDay, lastDays, roundTop } from './days';

describe('days', () => {
  it('counts back from today, also over a change of year and of clock', () => {
    expect(lastDays(3, new Date(2027, 0, 1, 23, 59))).toEqual([
      '2026-12-30',
      '2026-12-31',
      '2027-01-01',
    ]);
    const all = lastDays(90, new Date(2026, 3, 30, 0, 1));
    expect(new Set(all).size).toBe(90);
    expect(all.at(-1)).toBe('2026-04-30');
  });

  it('keeps the days without calls', () => {
    const use = { errors: 0, local: false, first_word: null, speed: null, cost_is_maximum: false };
    const counts = { calls: 1, input_tokens: 1, cached_tokens: 0, output_tokens: 1, cost: 0 };
    const model = (id: string, provider: string) => ({ id, name: id, provider, ...use, ...counts });
    const models = [model('a', 'openai'), model('b', 'mistral'), model('c', 'mistral')];
    const days = [
      { day: '2026-12-02', model_id: 'a', cost: 5 },
      { day: '2026-12-02', model_id: 'b', cost: 1 },
      { day: '2026-12-02', model_id: 'c', cost: 2 },
    ];
    expect(byDay(['2026-12-01', '2026-12-02'], { models, days })).toEqual([
      { day: '2026-12-01', total: 0, parts: [] },
      {
        day: '2026-12-02',
        total: 8,
        parts: [
          { provider: 'mistral', cost: 3 },
          { provider: 'openai', cost: 5 },
        ],
      },
    ]);
  });

  it.each([
    [0, 1],
    [1, 1],
    [1_100_000, 2_000_000],
    [3_400, 5_000],
    [51, 100],
  ])('rounds %d up to %d', (value, top) => {
    expect(roundTop(value)).toBe(top);
  });
});
